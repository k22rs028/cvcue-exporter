"""Minimal mock of the CV-CUE REST API for testing cvcue-exporter.

POST /mock/expire invalidates all sessions to simulate an idle timeout.
"""
import json
import os
import secrets
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

KEY_ID, KEY_VALUE = "KEY-TEST-1", "s3cret"
sessions = set()
stats = {"logins": 0, "requests": []}


def loc(i):
    return {"type": "locallocationid", "id": i}


TREE = {
    "rootLocationId": loc(0),
    "locations": {
        "0": {"id": loc(0), "name": "Locations"},
        "1": {"id": loc(1), "parentId": loc(0), "name": "Hall A"},
        "2": {"id": loc(2), "parentId": loc(1), "name": "1F"},
        "3": {"id": loc(3), "parentId": loc(1), "name": "2F"},
    },
}


def radio(rid, band, ch, ssids, active=True):
    return {
        "radioId": rid, "operatingBand": band, "active": active, "channel": ch,
        "noiseFloor": -95, "txPower": 14, "rfUtilization": 31, "retryRate": 7,
        "upstreamUsage": 1200, "downstreamUsage": 5400, "worstClientRssi": -78,
        "wirelessInterfaces": [
            {"ssid": s, "bssid": f"aa:bb:{rid}:{i}", "active": active, "numAssocClients": n}
            for i, (s, n) in enumerate(ssids)
        ],
    }


DEVICES = [
    {"boxId": 101, "name": "hall-01", "macaddress": "00:11:74:00:00:01", "model": "C-360",
     "softwareVersion": "18.0.0-12", "ipAddress": "10.0.0.11", "locationId": loc(2),
     "active": True, "connectionStatus": "CONNECTED", "upSince": 1764900000000, "assocCount": 42,
     "state": "ACTIVE", "deviceConfigStatus": "ACTIVE", "configPushStatus": "APPLIED",
     "upgradeProgressStatus": "UNKNOWN", "firmwareVersionComplianceStatus": "YES",
     "powerSource": "PoE+", "lowPowerSupply": False, "meshEnabled": False, "failSafeMode": False,
     "anyTunnelsDown": "NO", "missingVlansDetected": False, "monitoredVlanCount": 3, "totalVlanCount": 4,
     "deviceBootTime": 1764900000000, "lastCrashedTime": 1764000000000,
     "rebootInfo": {"lastRebootSeverity": 1, "lastRebootSubcategory": 2, "lastRebootReasonId": 17},
     "wiredInterfaces": [{"name": "eth0", "primaryInterface": True, "linkStatus": 1, "linkSpeed": 2500,
                          "requestedPoEPower": 25.5, "negotiatedPoEPower": 25.5, "poEPortName": "Ethernet12",
                          "nativeVLAN": 10, "commVLAN": 10, "switchName": "leaf-1", "switchPortId": "Ethernet12",
                          "switchVendor": "Arista", "switchChassisId": "00:1c:73:00:00:01",
                          "v4defaultGateway": "10.0.0.1", "v4dhcpServerIp": "10.0.0.53", "v4nameServer": "10.0.0.53"}],
     "healthStats": {"minCpuUtilization": 1200, "avgCpuUtilization": 2534, "maxCpuUtilization": 6100,
                     "lastAvgCpuUtilization": 2400, "minMemoryUtilization": 4000,
                     "avgMemoryUtilization": 4550, "maxMemoryUtilization": 5000,
                     "lastAvgMemoryUtilization": 4500},
     "radios": [radio(0, "BAND_2_4_GHZ", 6, [("event", 10), ("staff", 2)]),
                radio(1, "BAND_5_GHZ", 36, [("event", 28), ("staff", 2)])]},
    {"boxId": 102, "name": "hall-02", "macaddress": "00:11:74:00:00:02", "model": "C-360",
     "softwareVersion": "18.0.0-12", "ipAddress": "10.0.0.12", "locationId": loc(3),
     "active": True, "upSince": 1764900500000, "assocCount": 17, "healthStats": None,
     "radios": [radio(0, "BAND_2_4_GHZ", 11, [("event", 5)]),
                radio(1, "BAND_5_GHZ", 149, [("event", 12)])]},
    {"boxId": 103, "name": 'lobby "east"', "macaddress": "00:11:74:00:00:03", "model": "C-330",
     "softwareVersion": "17.1.0-3", "ipAddress": "10.0.0.13", "locationId": 4,
     "active": False, "assocCount": 0, "radios": None},
]

RADIOS = [
    {"radioId": 0, "boxId": 101, "apName": "hall-01", "protocol": "BG", "active": True, "channel": 6,
     "enabled": True, "apModeConfigured": True, "txPowerMode": "AUTO", "channelSelectionMode": "AUTO",
     "channelWidth": 0, "channelPunctured": False,
     "numberOfClients": 12, "totalChanUtil": 41, "selfTx": 12, "selfRx": 9, "obssUtil": 15, "nonWifiUtil": 5},
    {"radioId": 1, "boxId": 101, "apName": "hall-01", "protocol": "A", "active": True, "channel": 36,
     "numberOfClients": 30, "totalChanUtil": 22, "selfTx": 8, "selfRx": 6, "obssUtil": 7, "nonWifiUtil": 1},
    {"radioId": 0, "boxId": 102, "apName": "hall-02", "protocol": "BG", "active": True, "channel": 11,
     "numberOfClients": 5, "totalChanUtil": 18},
    {"radioId": 1, "boxId": 102, "apName": "hall-02", "protocol": "A", "active": True, "channel": 149,
     "numberOfClients": 12, "totalChanUtil": 9},
    # radio of an AP that is not in the device list
    {"radioId": 2, "boxId": 999, "apName": "ghost-ap", "protocol": "SIX", "active": True, "channel": 37,
     "numberOfClients": 1, "locationId": loc(2)},
]


WLANS = [
    {"ssidProfileId": 1, "ssid": "event", "securityType": "WPA2_PSK", "guest": True,
     "numberOfBGClients": 15, "numberOfAClients": 40, "numberOf6GhzClients": 0, "numberOfMLOClients": 0,
     "numberOfBGRadios": 2, "numberOfARadios": 2, "numberOf6GhzRadios": 0, "numberOfDevices": 2,
     "uplinkUsage": 123456, "downlinkUsage": 654321},
    {"ssidProfileId": 2, "ssid": "staff", "securityType": "WPA2_802_1X", "guest": False,
     "numberOfBGClients": 0, "numberOfAClients": 2, "numberOfDevices": 1},
]


def wclient(i, box, ap, ssid, proto, sig):
    return {"active": True, "activeStatus": True, "snr": sig + 95, "osType": ["iOS", "Android", "Windows"][i % 3],
            "vlanId": 100 if ssid == "event" else 200, "group": "AUTHORIZED", "bandCapability": "CAPABILITY_DUAL_BAND",
            "sticky": sig < -80, "poorCoverage": sig < -78, "misbehaving": "NO", "averageDataRate": 300,
            "radio": {"signalStrength": sig, "protocol": proto, "channel": 36 if proto == "A" else 6, "ssid": ssid,
                      "associatedAPName": ap, "assocManagedDeviceBoxId": box, "uplinkDataRate": 200 + i,
                      "downlinkDataRate": 400 + i, "uplinkUsage": 1000 + i, "downlinkUsage": 5000 + i,
                      "retryRate": 5.5}}


CLIENTS = ([wclient(i, 101, "hall-01", "event", "A", -50 - (i * 7) % 40) for i in range(28)]
           + [wclient(i, 101, "hall-01", "staff", "A", -60) for i in range(2)]
           + [wclient(i, 101, "hall-01", "event", "BG", -70) for i in range(10)]
           + [wclient(i, 102, "hall-02", "event", "A", -65) for i in range(12)])

DETECTED = ([{"group": "AUTHORIZED", "active": True, "radios": [{"channel": 36, "protocol": "A"}, {"channel": 6, "protocol": "BG"}]}]
            + [{"group": "EXTERNAL", "active": True, "radios": [{"channel": c, "protocol": "A"}]} for c in [36, 36, 44, 149]]
            + [{"group": "ROGUE", "active": True, "radios": [{"channel": 1, "protocol": "BG"}]}])

now_ms = int(__import__("time").time() * 1000)
DEVICE_LOGS = [{"id": 1, "deviceName": "hall-02", "deviceBoxId": 102, "typeId": 5, "category": "AP",
                "level": "INFO", "creationDate": now_ms - 300000, "name": "AP Connected",
                "enDescription": "AP hall-02 connected"}]
EVENTS = [{"id": 10, "majorType": "SYSTEM", "intermediateType": None, "minorType": 300, "summary": "Device hall-03 is down",
           "eventSeverity": "HIGH", "activityStatus": "LIVE", "startTime": now_ms - 600000,
           "locationId": {"type": "locallocationid", "id": 2}}]
HEALTH = {"parentLocHealthMetrics": {"locationId": {"type": "locallocationid", "id": 1}, "locationName": "Hall A",
          "data": {"connectivity": {"successCount": 90, "successPercent": 90, "totalCount": 100, "association": 3,
                                    "authentication": 5, "dhcp": 2, "dns": 0},
                   "performance": {"successCount": 80, "successPercent": 80, "totalCount": 100, "lowCoverage": 12,
                                   "highRetryRate": 8},
                   "wips": {"successCount": 1, "successPercent": 100, "totalCount": 1, "authorized": 1,
                            "external": 4, "rogue": 1, "totalAps": 6, "unCategorized": 0}}},
          "children": [{"locationId": {"type": "locallocationid", "id": 2}, "locationName": "1F",
                        "data": {"connectivity": {"successCount": 50, "successPercent": 95, "totalCount": 52}}}]}
CONNECTIVITY = {"successCount": 950, "failureCount": 37,
                "successDetails": [{"code": 1, "warning": "Slow DHCP", "count": 12}],
                "failureDetails": [{"code": 101, "failure": "Authentication timeout", "count": 25},
                                   {"code": 201, "failure": "DHCP failure", "count": 12}]}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        sys.stdout.write("mock: " + fmt % args + "\n")
        sys.stdout.flush()

    def send_json(self, code, body, headers=None):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authed(self):
        cookie = self.headers.get("Cookie", "")
        sid = dict(p.strip().split("=", 1) for p in cookie.split(";") if "=" in p).get("JSESSIONID")
        return sid in sessions

    def do_POST(self):
        u = urlparse(self.path)
        if u.path == "/mock/devicelog":
            b = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
            DEVICE_LOGS.append({"id": max(d["id"] for d in DEVICE_LOGS) + 1, "deviceName": b["ap"], "level": b.get("level", "ERROR"),
                                "creationDate": int(__import__("time").time() * 1000), "name": b["name"],
                                "enDescription": b.get("text", "")})
            return self.send_json(200, {"ok": True})
        if u.path == "/mock/expire":
            sessions.clear()
            return self.send_json(200, {"expired": True})
        if u.path == "/wifi/api/session":
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
            ok = (body.get("type") == "apikeycredentials" and body.get("keyId") == KEY_ID
                  and body.get("keyValue") == KEY_VALUE and isinstance(body.get("timeout"), int))
            if not ok:
                return self.send_json(401, {"errorcode": "AUTH_FAILED", "message": "bad credentials"})
            sid = secrets.token_hex(8)
            sessions.add(sid)
            stats["logins"] += 1
            return self.send_json(200, {"clientIdentifier": body.get("clientIdentifier")},
                                  {"Set-Cookie": f"JSESSIONID={sid}; Path=/; Secure; HttpOnly"})
        self.send_json(404, {"message": "not found"})

    def do_DELETE(self):
        if urlparse(self.path).path == "/wifi/api/session":
            return self.send_json(200, {})
        self.send_json(404, {})

    def do_GET(self):
        u = urlparse(self.path)
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        if u.path == "/mock/stats":
            return self.send_json(200, {"logins": stats["logins"], "sessions": len(sessions)})
        if not self.authed():
            return self.send_json(401, {"errorcode": "SESSION_EXPIRED", "message": "login required"})
        start, size = int(q.get("startindex", 0)), int(q.get("pagesize", 1000))
        if u.path == "/wifi/api/locations/tree":
            return self.send_json(200, TREE)
        if u.path == "/wifi/api/manageddevices/aps":
            assert q.get("fetchradios") == "true" and q.get("populatewiredinterfaces") == "true"
            return self.send_json(200, {"managedDevices": DEVICES[start:start + size],
                                        "totalCount": len(DEVICES)})
        if u.path == "/wifi/api/manageddevices/aps/wlans":
            return self.send_json(200, WLANS)
        if u.path == "/wifi/api/clients":
            assert q.get("activestatus") == "true"
            return self.send_json(200, {"clientList": CLIENTS[start:start + size], "totalCount": len(CLIENTS)})
        if u.path == "/wifi/api/aps":
            return self.send_json(200, {"apList": DETECTED[start:start + size], "totalCount": len(DETECTED)})
        if u.path == "/wifi/api/troubleshooting/devicelogs":
            logs = sorted(DEVICE_LOGS, key=lambda d: d["creationDate"], reverse=True)
            return self.send_json(200, {"deviceLogs": logs[start:start + size], "totalCount": len(logs)})
        if u.path == "/wifi/api/events":
            ev = sorted(EVENTS, key=lambda d: d["id"], reverse=True)
            return self.send_json(200, {"eventList": ev[start:start + size], "totalCount": len(ev)})
        if u.path == "/wifi/api/troubleshooting/networkhealth":
            # 実機はミリ秒で解釈する。MOCK_HEALTH_UNIT=s で秒として解釈させられる
            per_sec = 1 if os.environ.get("MOCK_HEALTH_UNIT") == "s" else 1000
            if int(q["fromtime"]) > time.time() * per_sec:
                return self.send_json(400, {"status": 400, "errors": [{
                    "errorCode": "ERROR_CODE_INVALID_INPUT_START_TIME_GREATER_THAN_CURRENT_TIME",
                    "message": "Invalid input, start time can not be greater than current time."}]})
            return self.send_json(200, HEALTH)
        if u.path == "/wifi/api/troubleshooting/clients/connectivitystats":
            return self.send_json(200, CONNECTIVITY)
        if u.path == "/wifi/api/manageddevices/aps/radios":
            return self.send_json(200, {"managedWifiRadios": RADIOS[start:start + size],
                                        "totalCount": len(RADIOS)})
        self.send_json(404, {"message": "not found"})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18080
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
