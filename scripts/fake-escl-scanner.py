"""A fake network (eSCL) scanner for testing ScanMaster's busy-scanner wait, on this computer only.

    python fake-escl-scanner.py PORT BUSY_COUNT LOG_FILE

The first BUSY_COUNT requests to start a scan are answered "503 busy" (-1: always busy); after that a
scan job is accepted and gives one small picture. Every request is appended to LOG_FILE as "METHOD path".
"""
import http.server
import struct
import sys
import zlib

PORT, BUSY, LOG = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
posts = 0


def picture():
    width, height = 240, 160
    rows = b"".join(b"\x00" + bytes((x + y) % 256 for x in range(width)) for y in range(height))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def note(self):
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(f"{self.command} {self.path}\n")

    def reply(self, status, body=b"", headers=()):
        self.send_response(status)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        global posts
        self.note()
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        posts += 1
        if BUSY < 0 or posts <= BUSY:
            return self.reply(503)
        self.reply(201, headers=[("Location", f"http://127.0.0.1:{PORT}/eSCL/ScanJobs/job1")])

    def do_GET(self):
        self.note()
        if self.path.endswith("/NextDocument"):
            return self.reply(200, picture(), [("Content-Type", "image/png")])
        if self.path.endswith("/ScannerStatus"):
            return self.reply(200, b"<scan:ScannerStatus xmlns:scan='http://schemas.hp.com/imaging/escl/2011/05/03'><pwg:State xmlns:pwg='http://www.pwg.org/schemas/2010/12/sm'>Idle</pwg:State></scan:ScannerStatus>", [("Content-Type", "text/xml")])
        self.reply(404)

    def do_DELETE(self):
        self.note()
        self.reply(200)


http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
