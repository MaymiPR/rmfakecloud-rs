#!/usr/bin/env python3
"""Parity harness: plays the same scripted session (web ui + tablet) against two servers
and reports every difference in the normalized responses.

    parity.py http://localhost:3901 http://localhost:3902

Both servers need the same JWT_SECRET_KEY and these accounts (see run.sh):
    test / testpass   admin, sync 1.5
    old  / oldpass    sync 1.0
Only the python standard library is used.
"""
import base64, hashlib, http.client, io, json, os, re, socket, struct, sys, time, urllib.parse, zipfile, zlib

UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
JWT = re.compile(r"eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+")
TIME = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)")
HEX64 = re.compile(r"\b[0-9a-f]{64}\b")
PORT = re.compile(r"localhost:\d+")
NUM = re.compile(r"\b\d{10,}\b")


def norm(s):
    if isinstance(s, bytes):
        try:
            s = s.decode()
        except UnicodeDecodeError:
            return "<%d bytes sha %s>" % (len(s), hashlib.sha256(s).hexdigest()[:12])
    for rx, rep in ((JWT, "<jwt>"), (UUID, "<uuid>"), (TIME, "<time>"), (HEX64, "<hash>"), (PORT, "localhost:<port>"), (NUM, "<n>")):
        s = rx.sub(rep, s)
    return s


def norm_json(v):
    if isinstance(v, dict):
        return {k: norm_json(x) for k, x in v.items()}
    if isinstance(v, list):
        return [norm_json(x) for x in v]
    if isinstance(v, str):
        return norm(v)
    if isinstance(v, int) and not isinstance(v, bool) and v >= 10**9:
        return "<n>"
    return v


def crc32c(data):
    crc = 0xFFFFFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = (crc >> 1) ^ (0x82F63B78 & -(crc & 1))
    return base64.b64encode(struct.pack(">I", crc ^ 0xFFFFFFFF)).decode()


def jwt_payload(tok):
    p = tok.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(p + "=" * (-len(p) % 4)))


class Session:
    def __init__(self, base, log):
        u = urllib.parse.urlparse(base)
        self.host, self.port = u.hostname, u.port
        self.log = log

    def req(self, name, method, path, body=None, headers=None, keep=("x-goog-hash", "x-goog-generation", "content-disposition"), mode="full"):
        """mode: full = compare status+headers+body, status = status only, shape = status + json key structure"""
        c = http.client.HTTPConnection(self.host, self.port, timeout=40)
        h = dict(headers or {})
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
            h.setdefault("Content-Type", "application/json")
        if isinstance(body, str):
            body = body.encode()
        c.request(method, path, body=body, headers=h)
        r = c.getresponse()
        data = r.read()
        hdrs = {k.lower(): v for k, v in r.getheaders()}
        c.close()
        rec = {"name": name, "status": r.status}
        if mode != "status":
            rec["headers"] = {k: norm(hdrs[k]) for k in keep if k in hdrs}
            ct = hdrs.get("content-type", "")
            if mode == "shape":
                try:
                    rec["body"] = shape(json.loads(data))
                except Exception:
                    rec["body"] = "<not json>"
            elif "json" in ct:
                try:
                    rec["body"] = norm_json(json.loads(data))
                except Exception:
                    rec["body"] = norm(data)
            else:
                rec["body"] = norm(data)
        self.log.append(rec)
        return r.status, hdrs, data

    def note(self, name, value):
        self.log.append({"name": name, "value": value})


def shape(v):
    if isinstance(v, dict):
        return {k: shape(x) for k, x in sorted(v.items())}
    if isinstance(v, list):
        return [shape(v[0])] if v else []
    return type(v).__name__


def multipart(fields, files):
    b = "----parity%d" % int(time.time() * 1000)
    out = io.BytesIO()
    for k, v in fields:
        out.write(("--%s\r\nContent-Disposition: form-data; name=\"%s\"\r\n\r\n%s\r\n" % (b, k, v)).encode())
    for k, fn, ct, data in files:
        out.write(("--%s\r\nContent-Disposition: form-data; name=\"%s\"; filename=\"%s\"\r\nContent-Type: %s\r\n\r\n" % (b, k, fn, ct)).encode())
        out.write(data)
        out.write(b"\r\n")
    out.write(("--%s--\r\n" % b).encode())
    return out.getvalue(), {"Content-Type": "multipart/form-data; boundary=" + b}


class Ws:
    """Just enough of a websocket client to receive text frames."""

    def __init__(self, host, port, path, headers):
        self.s = socket.create_connection((host, port), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode()
        req = "GET %s HTTP/1.1\r\nHost: %s:%d\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n" % (path, host, port, key)
        for k, v in headers.items():
            req += "%s: %s\r\n" % (k, v)
        self.s.sendall((req + "\r\n").encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = self.s.recv(4096)
            if not chunk:
                break
            buf += chunk
        self.status = int(buf.split(b" ", 2)[1]) if buf else 0
        self.buf = buf.split(b"\r\n\r\n", 1)[1] if b"\r\n\r\n" in buf else b""

    def _read(self, n):
        while len(self.buf) < n:
            chunk = self.s.recv(4096)
            if not chunk:
                raise EOFError
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def recv_text(self, timeout=5):
        self.s.settimeout(timeout)
        try:
            while True:
                b0, b1 = self._read(2)
                ln = b1 & 0x7F
                if ln == 126:
                    ln = struct.unpack(">H", self._read(2))[0]
                elif ln == 127:
                    ln = struct.unpack(">Q", self._read(8))[0]
                data = self._read(ln)
                if b0 & 0x0F == 1:
                    return data.decode()
                if b0 & 0x0F == 8:
                    return None
        except (socket.timeout, EOFError):
            return None

    def close(self):
        try:
            self.s.close()
        except Exception:
            pass


PDF = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n"


def sha(b):
    return hashlib.sha256(b).hexdigest()


def index(entries):
    return ("3\n" + "".join("%s:%s:%s:%d:%d\n" % e for e in entries)).encode()


def entries_hash(entries):
    h = hashlib.sha256()
    for e in sorted(entries, key=lambda e: e[2]):
        h.update(bytes.fromhex(e[0]))
    return h.hexdigest()


def tree_names(v):
    """The document tree with ids dropped: (name, kind, children)."""
    out = []
    for e in v or []:
        out.append([e.get("name"), "dir" if e.get("isFolder") else e.get("type"), tree_names(e.get("children")) if e.get("isFolder") else e.get("size")])
    return out


def scenario(base, log):
    s = Session(base, log)
    J = {"Content-Type": "application/json"}

    # ---- anonymous endpoints
    s.req("health", "GET", "/health", mode="status")
    s.req("discovery endpoints", "GET", "/discovery/v1/endpoints")
    s.req("discovery webapp", "GET", "/discovery/v1/webapp")
    s.req("service locator", "GET", "/service/json/1/document-storage")
    s.req("service locator blob", "GET", "/service/json/1/blob-storage")
    s.req("beta get", "GET", "/settings/v1/beta")
    s.req("beta post", "POST", "/settings/v1/beta", body="{}")
    s.req("mdm v0", "GET", "/mdm/devices/v0/instruction")
    s.req("mdm", "GET", "/mdm/v1/instruction")
    s.req("mdm status", "POST", "/mdm/v1/instruction/status", body="{}")
    s.req("analytics", "POST", "/analytics/v2/events", body="{}")
    s.req("report", "POST", "/v1/reports", body="x")
    s.req("unknown api", "GET", "/api/nothing")
    s.req("unknown ui api", "GET", "/ui/api/nothing", mode="status")
    s.req("unknown post", "POST", "/nothing", body="x")
    s.req("spa fallback", "GET", "/some/ui/route", mode="status")
    s.req("api without token", "GET", "/sync/v3/root")
    s.req("api bad token", "GET", "/sync/v3/root", headers={"Authorization": "Bearer nope"})
    s.req("ui without token", "GET", "/ui/api/documents")
    s.req("blob bad signature", "GET", "/blobstorage?uid=test&blobid=root&exp=9999999999&scope=read&signature=00")
    s.req("storage bad token", "GET", "/storage/abc")

    # ---- web login
    s.req("login wrong password", "POST", "/ui/api/login", body={"email": "test", "password": "wrong"})
    s.req("login unknown user", "POST", "/ui/api/login", body={"email": "nobody", "password": "x"})
    s.req("login garbage", "POST", "/ui/api/login", body="{", headers=J)
    st, h, data = s.req("login", "POST", "/ui/api/login", body={"email": "test", "password": "testpass"})
    web = data.decode()
    claims = jwt_payload(web)
    s.note("web claims", {k: norm(json.dumps(v)) for k, v in sorted(claims.items()) if k not in ("exp", "iat")})
    s.note("web token has iat", "iat" in claims)
    s.note("web token lifetime h", round((claims["exp"] - time.time()) / 3600))
    cookie = h.get("set-cookie", "")
    s.note("cookie attrs", sorted(a.strip().split("=")[0].lower() for a in cookie.split(";")[1:]))
    # the web ui marks its changes as its own (Go ignores the header)
    W = {"Cookie": cookie.split(";")[0], "X-RM-Request": "parity"}
    WB = {"Authorization": "Bearer " + web}
    s.req("head ui", "HEAD", "/ui/api/", headers=W)
    s.req("head ui bearer", "HEAD", "/ui/api/", headers=WB)
    s.req("empty tree", "GET", "/ui/api/documents", headers=W)

    # ---- pairing
    st, h, data = s.req("newcode", "GET", "/ui/api/newcode", headers=W, mode="status")
    code = json.loads(data)
    s.note("code format", bool(re.fullmatch(r"[a-z]{8}", code)))
    s.req("pair bad code", "POST", "/token/json/2/device/new", body={"code": "zzzzzzzz", "deviceDesc": "remarkable", "deviceID": "dev1"})
    st, h, data = s.req("pair", "POST", "/token/json/2/device/new", body={"code": code.upper(), "deviceDesc": "remarkable", "deviceID": "dev1"})
    dev = data.decode()
    s.note("device claims", {k: v for k, v in jwt_payload(dev).items() if k != "iat"})
    s.note("device token has iat", "iat" in jwt_payload(dev))
    s.req("pair code reuse", "POST", "/token/json/2/device/new", body={"code": code, "deviceDesc": "remarkable", "deviceID": "dev1"})
    s.req("user token without device token", "POST", "/token/json/2/user/new")
    s.req("user token with web token", "POST", "/token/json/2/user/new", headers=WB)
    st, h, data = s.req("user token", "POST", "/token/json/2/user/new", headers={"Authorization": "Bearer " + dev})
    usr = data.decode()
    uc = jwt_payload(usr)
    s.note("user claims", {k: norm(json.dumps(v)) for k, v in sorted(uc.items()) if k not in ("exp", "iat", "nbf", "jti")})
    s.note("user token lifetime h", round((uc["exp"] - uc["iat"]) / 3600))
    s.note("jti format", base64.b64decode(uc["jti"])[:3].decode() + "…" + base64.b64decode(uc["jti"])[-2:].decode())
    A = {"Authorization": "Bearer " + usr}
    s.req("device token as user token", "GET", "/sync/v3/root", headers={"Authorization": "Bearer " + dev})
    s.req("web token as user token", "GET", "/sync/v3/root", headers=WB)
    s.req("user token as web token", "GET", "/ui/api/documents", headers=A)
    s.req("device delete", "POST", "/token/json/2/device/delete", headers={"Authorization": "Bearer " + dev})
    s.req("device delete v3 no token", "POST", "/token/json/3/device/delete")
    s.req("user token after unpair", "POST", "/token/json/2/user/new", headers={"Authorization": "Bearer " + dev}, mode="status")

    # ---- notifications socket of a second device
    st, h, data = s.req("newcode 2", "GET", "/ui/api/newcode", headers=W, mode="status")
    st, h, data = s.req("pair 2", "POST", "/token/json/2/device/new", body={"code": json.loads(data), "deviceDesc": "desktop-windows", "deviceID": "dev2"}, mode="status")
    st, h, data = s.req("user token 2", "POST", "/token/json/2/user/new", headers={"Authorization": "Bearer " + data.decode()}, mode="status")
    A2 = {"Authorization": "Bearer " + data.decode()}
    s.req("user token of an unpaired device", "GET", "/sync/v3/root", headers=A, mode="status")
    # the first device is unpaired: the tablet steps go on as a third device, so the socket above sees its changes
    st, h, data = s.req("newcode 3", "GET", "/ui/api/newcode", headers=W, mode="status")
    st, h, data = s.req("pair 3", "POST", "/token/json/2/device/new", body={"code": json.loads(data), "deviceDesc": "remarkable", "deviceID": "dev3"}, mode="status")
    st, h, data = s.req("user token 3", "POST", "/token/json/2/user/new", headers={"Authorization": "Bearer " + data.decode()}, mode="status")
    A = {"Authorization": "Bearer " + data.decode()}
    ws = Ws(s.host, s.port, "/notifications/ws/json/1", A2)
    s.note("ws status", ws.status)
    s.note("ws without token", Ws(s.host, s.port, "/notifications/ws/json/1", {}).status)
    time.sleep(0.3)

    def ws_event(name):
        t = ws.recv_text(3)
        ev = json.loads(t) if t else None
        if ev and ev["message"].get("data"):
            # the payload travels base64 encoded
            raw = base64.b64decode(ev["message"]["data"]).decode()
            try:
                ev["message"]["data"] = json.loads(raw)
            except ValueError:
                ev["message"]["data"] = raw
        s.note("ws " + name, norm_json(ev))

    def ws_drain():
        # the Rust server also tells the tablets to sync after ui renames/deletes/new folders (Go only after uploads)
        while ws.recv_text(0.4) is not None:
            pass

    # ---- sync 1.5 as the tablet
    s.req("root v3 new account", "GET", "/sync/v3/root", headers=A)
    st, h, data = s.req("root v4 new account", "GET", "/sync/v4/root", headers=A)
    # like a tablet, continue from the generation the server reported (0, or 1 with an empty root)
    g0 = json.loads(data).get("generation", 0)

    def rel(name, data):
        """Generations are compared relative to the starting one."""
        v = json.loads(data)
        s.note(name + " (relative)", {k: (x - g0 if k == "generation" else norm_json(x)) for k, x in v.items()})
    s.req("missing blob", "GET", "/sync/v3/files/" + "ab" * 32, headers=A)
    doc_id = "11111111-2222-3333-4444-555555555555"
    meta = json.dumps({"visibleName": "Tablet Notes", "type": "DocumentType", "parent": "", "lastModified": "1700000000000", "version": 1, "deleted": False, "pinned": False, "synced": True, "tags": ["keep-me"]}).encode()
    content = json.dumps({"fileType": "pdf", "pageCount": 1, "sizeInBytes": str(len(PDF)), "textScale": 1.5}).encode()
    files = [(sha(meta), "0", doc_id + ".metadata", 0, len(meta)), (sha(content), "0", doc_id + ".content", 0, len(content)), (sha(PDF), "0", doc_id + ".pdf", 0, len(PDF))]
    doc_index = index(files)
    doc_hash = entries_hash(files)
    root_entries = [(doc_hash, "80000000", doc_id, len(files), len(PDF))]
    root_index = index(root_entries)
    root_hash = entries_hash(root_entries)
    for name, h_, blob in (("metadata", sha(meta), meta), ("content", sha(content), content), ("pdf", sha(PDF), PDF), ("doc index", doc_hash, doc_index), ("root index", root_hash, root_index)):
        s.req("put blob " + name, "PUT", "/sync/v3/files/" + h_, body=blob, headers=dict(A, **{"rm-filename": name, "x-goog-hash": "crc32c=" + crc32c(blob)}))
    st, h, data = s.req("get blob", "GET", "/sync/v3/files/" + sha(meta), headers=A)
    s.note("blob crc matches", h.get("x-goog-hash") == "crc32c=" + crc32c(meta) and data == meta)
    s.req("put root garbage", "PUT", "/sync/v3/root", body="{", headers=A)
    st, h, data = s.req("put root gen 0", "PUT", "/sync/v3/root", body={"generation": g0, "hash": root_hash, "broadcast": True}, headers=A, mode="shape")
    rel("put root gen 0", data)
    ws_event("after root broadcast")
    s.req("put root stale", "PUT", "/sync/v3/root", body={"generation": g0, "hash": root_hash, "broadcast": False}, headers=A)
    st, h, data = s.req("put root gen 1", "PUT", "/sync/v3/root", body={"generation": g0 + 1, "hash": root_hash, "broadcast": False}, headers=A, mode="shape")
    rel("put root gen 1", data)
    ws_event("no broadcast")
    st, h, data = s.req("root v3", "GET", "/sync/v3/root", headers=A, mode="shape")
    rel("root v3", data)
    st, h, data = s.req("root v4", "GET", "/sync/v4/root", headers=A, mode="shape", keep=())
    rel("root v4", data)
    s.note("root v4 crc header matches body", h.get("x-goog-hash") == "crc32c=" + crc32c(data))
    s.req("check files", "POST", "/sync/v3/check-files", body={"filename": "x", "files": [sha(meta), "ab" * 32], "reason": "t"}, headers=A)
    s.req("missing", "GET", "/sync/v3/missing", headers=A)
    s.req("sync complete v1", "POST", "/api/v1/sync-complete", headers=A, mode="shape")
    ws_event("sync complete")
    s.req("sync complete v2", "POST", "/sync/v2/sync-complete", body={"generation": 2}, headers=A, mode="shape")
    ws_event("sync complete v2")
    s.req("sync report", "POST", "/sync/reports/v1", body="{}", headers=A)

    # signed url flavour (older clients, rmapi)
    s.req("signed url no path", "POST", "/sync/v2/signed-urls/downloads", body={"http_method": "GET"}, headers=A)
    st, h, data = s.req("signed download url", "POST", "/sync/v2/signed-urls/downloads", body={"http_method": "GET", "relative_path": "root"}, headers=A)
    url = json.loads(data)["url"]
    s.note("signed url params", sorted(urllib.parse.parse_qs(urllib.parse.urlparse(url).query).keys()))
    st, h, data = s.req("signed download root", "GET", url[url.index("/blobstorage"):], keep=("x-goog-hash",))
    s.note("signed download root generation (relative)", int(h.get("x-goog-generation", "-99")) - g0)
    st, h, data = s.req("signed upload url", "POST", "/api/v1/signed-urls/uploads", body={"http_method": "PUT", "relative_path": sha(b"blob via signed url"), "initial_sync": True}, headers=A)
    up = json.loads(data)["url"]
    s.req("signed upload blob", "PUT", up[up.index("/blobstorage"):], body=b"blob via signed url")
    s.req("read scope cannot write", "PUT", url[url.index("/blobstorage"):], body=b"x")
    s.req("write scope cannot read", "GET", up[up.index("/blobstorage"):])
    st, h, data = s.req("signed upload url root", "POST", "/sync/v2/signed-urls/uploads", body={"http_method": "PUT", "relative_path": "root"}, headers=A)
    rooturl = json.loads(data)["url"]
    rootpath = rooturl[rooturl.index("/blobstorage"):]
    s.req("signed root stale generation", "PUT", rootpath, body=root_hash, headers={"x-goog-if-generation-match": str(g0 + 1)})
    st, h, data = s.req("signed root right generation", "PUT", rootpath, body=root_hash, headers={"x-goog-if-generation-match": str(g0 + 2)}, keep=())
    s.note("signed root new generation (relative)", int(h.get("x-goog-generation", "-99")) - g0)
    s.req("tampered url", "GET", url[url.index("/blobstorage"):].replace("blobid=root", "blobid=other"))

    # ---- the web ui sees what the tablet synced
    st, h, data = s.req("tree after tablet sync", "GET", "/ui/api/documents", headers=W, mode="status")
    t = json.loads(data)
    s.note("tree after tablet sync", [tree_names(t["Entries"]), tree_names(t["Trash"])])
    s.note("tree entry keys", sorted(t["Entries"][0].keys()))
    s.note("tree lastModified", t["Entries"][0]["lastModified"])
    st, h, data = s.req("download pdf", "GET", "/ui/api/documents/" + doc_id, headers=W, mode="status")
    s.note("pdf without ink is the original", data == PDF)
    st, h, data = s.req("download rmdoc", "GET", "/ui/api/documents/%s?type=rmdoc" % doc_id, headers=W, mode="status")
    s.note("rmdoc disposition", h.get("content-disposition"))
    s.note("rmdoc entries", sorted(zipfile.ZipFile(io.BytesIO(data)).namelist()))
    s.req("download unknown doc", "GET", "/ui/api/documents/nope", headers=W, mode="status")

    # ---- ui edits a sync 1.5 account
    body, mh = multipart([("parent", "root")], [("file", "Uploaded.pdf", "application/pdf", PDF)])
    st, h, data = s.req("ui upload", "POST", "/ui/api/documents/upload", body=body, headers=dict(W, **mh), mode="shape")
    up_id = json.loads(data)[0]["ID"]
    ws_event("after ui upload")
    body, mh = multipart([("parent", "root")], [("file", "notes.txt", "text/plain", b"x")])
    s.req("ui upload unsupported", "POST", "/ui/api/documents/upload", body=body, headers=dict(W, **mh), mode="status")
    st, h, data = s.req("ui create folder", "POST", "/ui/api/folders", body={"name": "Folder", "parentId": ""}, headers=W, mode="shape")
    folder_id = json.loads(data)["ID"]
    s.req("ui rename+move", "PUT", "/ui/api/documents", body={"documentId": up_id, "name": "Renamed", "parentId": folder_id}, headers=W)
    s.req("ui rename missing id", "PUT", "/ui/api/documents", body={"name": "x"}, headers=W, mode="status")
    s.req("ui rename unknown", "PUT", "/ui/api/documents", body={"documentId": "nope", "name": "x"}, headers=W, mode="status")
    st, h, data = s.req("tree after edits", "GET", "/ui/api/documents", headers=W, mode="status")
    t = json.loads(data)
    s.note("tree after edits", [tree_names(t["Entries"]), tree_names(t["Trash"])])
    ws_drain()
    # the tablet reads the result back and verifies every hash
    st, h, data = s.req("root after edits", "GET", "/sync/v3/root", headers=A, mode="shape")
    root = json.loads(data)
    s.note("generation after edits (relative)", root["generation"] - g0)
    st, h, data = s.req("root index after edits", "GET", "/sync/v3/files/" + root["hash"], headers=A, mode="status")
    lines = data.decode().split("\n")
    s.note("root index schema", lines[0])
    docs = [l.split(":") for l in lines[1:] if l]
    s.note("root hash valid", entries_hash([(d[0], d[1], d[2], int(d[3]), int(d[4])) for d in docs]) == root["hash"])
    report = []
    # the tablet's document first, then by file count: the order of the rows is that of random ids (sorted by id in
    # a root rmapi writes, as the cloud requires)
    for d in sorted(docs, key=lambda d: (d[2] != doc_id, int(d[3]))):
        st, h, data = s.req("doc index", "GET", "/sync/v3/files/" + d[0], headers=A, mode="status")
        fl = [l.split(":") for l in data.decode().split("\n")[1:] if l]
        ok = entries_hash([(f[0], f[1], f[2], int(f[3]), int(f[4])) for f in fl]) == d[0]
        metas = {}
        for f in fl:
            st, h, blob = s.req("doc file", "GET", "/sync/v3/files/" + f[0], headers=A, mode="status")
            ok = ok and sha(blob) == f[0] and len(blob) == int(f[4])
            if f[2].endswith(".metadata"):
                metas = json.loads(blob)
        report.append([d[1], int(d[3]), ok, sorted(f[2].split(".")[-1] for f in fl), metas.get("visibleName"), metas.get("type"), "in-folder" if metas.get("parent") == folder_id else metas.get("parent"), metas.get("version"), metas.get("tags")])
    s.note("account after edits", sorted(report, key=lambda r: str(r[4])))
    s.req("ui delete", "DELETE", "/ui/api/documents/" + up_id, headers=W)
    s.req("ui delete again", "DELETE", "/ui/api/documents/" + up_id, headers=W, mode="status")
    st, h, data = s.req("tree after delete", "GET", "/ui/api/documents", headers=W, mode="status")
    t = json.loads(data)
    s.note("tree after delete", [tree_names(t["Entries"]), tree_names(t["Trash"])])
    # rename the tablet's own document: unknown metadata fields
    s.req("ui rename tablet doc", "PUT", "/ui/api/documents", body={"documentId": doc_id, "name": "Tablet Notes 2", "parentId": ""}, headers=W)
    # rmdoc import
    st, h, rmdoc = s.req("download rmdoc 2", "GET", "/ui/api/documents/%s?type=rmdoc" % doc_id, headers=W, mode="status")
    body, mh = multipart([("parent", "root")], [("file", "again.rmdoc", "application/octet-stream", rmdoc)])
    s.req("ui upload duplicate rmdoc", "POST", "/ui/api/documents/upload", body=body, headers=dict(W, **mh), mode="shape")
    ws_drain()
    s.req("ui sync", "GET", "/ui/api/sync", headers=W)
    ws_event("after ui sync")

    # ---- read on remarkable uploads
    meta_hdr = base64.b64encode(json.dumps({"file_name": "From Extension"}).encode()).decode()
    s.req("doc v2 upload", "POST", "/doc/v2/files", body=PDF, headers=dict(A, **{"Rm-Meta": meta_hdr, "Content-Type": "application/pdf"}))
    s.req("doc v2 bad type", "POST", "/doc/v2/files", body=PDF, headers=dict(A, **{"Rm-Meta": meta_hdr, "Content-Type": "text/html"}), mode="status")
    s.req("doc v2 no meta", "POST", "/doc/v2/files", body=PDF, headers=dict(A, **{"Content-Type": "application/pdf"}))
    s.req("doc v2 options", "OPTIONS", "/doc/v2/files", headers=A)
    body, mh = multipart([("meta", json.dumps({"file_name": "From Extension v1"}))], [("file", "x.epub", "application/epub+zip", b"epub!")])
    s.req("doc v1 upload", "POST", "/doc/v1/files", body=body, headers=dict(A, **mh))
    st, h, data = s.req("tree after extension", "GET", "/ui/api/documents", headers=W, mode="status")
    s.note("tree after extension", [n[:2] for n in tree_names(json.loads(data)["Entries"])])

    ws_drain()

    # ---- email / hwr are not configured
    body, mh = multipart([("to", "a@b.c"), ("from", "x@y.z"), ("subject", "s"), ("html", "b")], [])
    s.req("email unconfigured", "POST", "/api/v2/document", body=body, headers=dict(A, **mh))
    s.req("hwr unconfigured", "POST", "/api/v1/page", body="{}", headers=A, mode="status")
    s.req("hwr empty", "POST", "/convert/v1/handwriting", body="", headers=A, mode="status")

    # ---- integrations
    s.req("integrations empty (tablet)", "GET", "/integrations/v1/", headers=A)
    s.req("integrations empty (ui)", "GET", "/ui/api/integrations", headers=W)
    st, h, data = s.req("integration create", "POST", "/ui/api/integrations", body={"provider": "webdav", "name": "My Dav", "address": "http://127.0.0.1:9/dav", "username": "u", "password": "p"}, headers=W)
    int_id = json.loads(data)["ID"]
    s.req("integration create ics", "POST", "/ui/api/integrations", body={"provider": "ics", "name": "Cal", "address": "http://127.0.0.1:9/cal.ics"}, headers=W)
    s.req("integration create localfs refused", "POST", "/ui/api/integrations", body={"provider": "localfs", "name": "Local", "path": "/"}, headers=W, mode="shape")
    s.req("integration get", "GET", "/ui/api/integrations/" + int_id, headers=W)
    s.req("integration get unknown", "GET", "/ui/api/integrations/nope", headers=W)
    # the whole integration, as the web ui sends it: a password left empty is kept only for the same address and user
    s.req("integration update", "PUT", "/ui/api/integrations/" + int_id, body={"provider": "webdav", "name": "Renamed Dav", "address": "http://127.0.0.1:9/dav", "username": "u", "insecure": True}, headers=W)
    s.req("integration list (ui)", "GET", "/ui/api/integrations", headers=W)
    s.req("integration list (tablet 3.29)", "GET", "/integrations/v2/instances", headers=dict(A, **{"User-Agent": "xochitl/3.29.1.0"}))
    s.req("integration list (tablet 3.20)", "GET", "/integrations/v1/", headers=dict(A, **{"User-Agent": "xochitl/3.20.0.92"}))
    s.req("integration unreachable", "GET", "/integrations/v2/storage/%s/folders/root" % int_id, headers=A, mode="status")
    s.req("integration unknown", "GET", "/integrations/v1/nope/folders/root", headers=A, mode="status")
    fid = base64.urlsafe_b64encode(b"/books/a.pdf").decode()
    s.req("integration metadata", "GET", "/integrations/v1/%s/files/%s/metadata" % (int_id, fid), headers=A)
    s.req("integration delete", "DELETE", "/ui/api/integrations/" + int_id, headers=W)
    s.req("integration delete again", "DELETE", "/ui/api/integrations/" + int_id, headers=W)

    # ---- passcode reset
    rid = "99999999-8888-7777-6666-555555555555"
    s.req("passcode create", "POST", "/passcode/v1/resets/" + rid, headers=A)
    s.req("passcode get", "GET", "/passcode/v1/resets/" + rid, headers=A)
    s.req("passcode list", "GET", "/ui/api/passcode/resets", headers=W)
    s.req("passcode approve", "POST", "/ui/api/passcode/resets/%s/approve" % rid, headers=W)
    ws_event("passcode approved")
    s.req("passcode get approved", "GET", "/passcode/v1/resets/" + rid, headers=A)
    s.req("passcode list after approve", "GET", "/ui/api/passcode/resets", headers=W)
    s.req("passcode approve unknown", "POST", "/ui/api/passcode/resets/nope/approve", headers=W)
    s.req("passcode dismiss", "DELETE", "/ui/api/passcode/resets/" + rid, headers=W)
    s.req("passcode get dismissed", "GET", "/passcode/v1/resets/" + rid, headers=A)

    # ---- screenshare over http
    s.req("screenshare no room", "POST", "/screenshare/v1/rooms/join-active", headers=A)
    s.req("screenshare no room (ui)", "GET", "/ui/api/screenshare/room", headers=W)
    st, h, data = s.req("screenshare create", "POST", "/screenshare/v1/rooms", headers=A)
    room = json.loads(data)["roomId"]
    ws_event("room created")
    s.req("screenshare get", "GET", "/screenshare/v1/rooms/" + room, headers=A)
    s.req("screenshare get unknown", "GET", "/screenshare/v1/rooms/nope", headers=A)
    s.req("screenshare join", "POST", "/screenshare/v1/rooms/join-active", headers=A2)
    s.req("screenshare join (ui)", "GET", "/ui/api/screenshare/room", headers=W)
    s.req("screenshare keepalive", "POST", "/screenshare/v1/rooms/%s/keepalive" % room, headers=A)
    s.req("screenshare broadcast", "POST", "/screenshare/v1/rooms/%s/messages/broadcast" % room, body={"payload": {"type": "hello", "n": 1}}, headers=A)
    ws_event("broadcast")
    s.req("screenshare direct", "POST", "/screenshare/v1/rooms/%s/messages/direct" % room, body={"targetClientId": "dev2", "payload": {"type": "webtrc", "payload": {"type": "offer", "sdp": "x"}}}, headers=A)
    ws_event("direct")
    s.req("screenshare broadcast unknown room", "POST", "/screenshare/v1/rooms/nope/messages/broadcast", body={}, headers=A)
    s.req("screenshare answer", "POST", "/ui/api/screenshare/room/%s/answer" % room, body={"targetClientId": "dev3", "payload": {"type": "answer", "sdp": "y"}}, headers=W)
    s.req("screenshare answer bad payload", "POST", "/ui/api/screenshare/room/%s/answer" % room, body={"targetClientId": "dev3", "payload": "nope"}, headers=W, mode="status")
    s.req("screenshare delete", "DELETE", "/screenshare/v1/rooms/" + room, headers=A)
    s.req("screenshare get deleted", "GET", "/screenshare/v1/rooms/" + room, headers=A)
    ws.close()

    # ---- users (admin)
    s.req("users list", "GET", "/ui/api/users", headers=W, mode="shape")
    s.req("user create", "POST", "/ui/api/users", body={"userid": "parityuser", "email": "p@example.com", "newpassword": "pw1"}, headers=W)
    s.req("user create invalid", "POST", "/ui/api/users", body={"userid": "x"}, headers=W, mode="status")
    s.req("user get", "GET", "/ui/api/users/parityuser", headers=W)
    s.req("user get unknown", "GET", "/ui/api/users/nobody", headers=W, mode="shape")
    s.req("user update", "PUT", "/ui/api/users", body={"userid": "parityuser", "email": "q@example.com", "newpassword": "pw2"}, headers=W)
    st, h, data = s.req("new user login", "POST", "/ui/api/login", body={"email": "parityuser", "password": "pw2"}, mode="status")
    U = {"Authorization": "Bearer " + data.decode()}
    s.note("new user roles", jwt_payload(data.decode()).get("Roles"))
    s.req("non admin users list", "GET", "/ui/api/users", headers=U)
    s.req("non admin cannot create", "POST", "/ui/api/users", body={"userid": "evil", "email": "e@example.com", "newpassword": "x"}, headers=U)
    s.req("non admin sees own empty tree", "GET", "/ui/api/documents", headers=U)
    s.req("non admin cannot read other docs", "GET", "/ui/api/documents/" + doc_id, headers=U, mode="status")
    s.req("change password wrong current", "POST", "/ui/api/profile", body={"userid": "parityuser", "currentPassword": "bad", "newPassword": "pw3"}, headers=U)
    s.req("change password other user", "POST", "/ui/api/profile", body={"userid": "test", "currentPassword": "pw2", "newPassword": "pw3"}, headers=U)
    s.req("change password", "POST", "/ui/api/profile", body={"userid": "parityuser", "currentPassword": "pw2", "newPassword": "pw3"}, headers=U, mode="status")
    s.req("login with new password", "POST", "/ui/api/login", body={"email": "parityuser", "password": "pw3"}, mode="status")
    s.req("user delete", "DELETE", "/ui/api/users/parityuser", headers=W)
    s.req("deleted user login", "POST", "/ui/api/login", body={"email": "parityuser", "password": "pw3"})
    s.req("register closed", "POST", "/ui/api/register", body={"email": "new", "password": "x"})
    s.req("logout", "GET", "/ui/api/logout", mode="status")

    # ---- sync 1.0 account
    st, h, data = s.req("old login", "POST", "/ui/api/login", body={"email": "old", "password": "oldpass"}, mode="status")
    s.note("old web scopes", jwt_payload(data.decode()).get("scopes"))
    OW = {"Authorization": "Bearer " + data.decode()}
    st, h, data = s.req("old newcode", "GET", "/ui/api/newcode", headers=OW, mode="status")
    st, h, data = s.req("old pair", "POST", "/token/json/2/device/new", body={"code": json.loads(data), "deviceDesc": "remarkable", "deviceID": "old1"}, mode="status")
    st, h, data = s.req("old user token", "POST", "/token/json/2/user/new", headers={"Authorization": "Bearer " + data.decode()}, mode="status")
    s.note("old scopes", jwt_payload(data.decode())["scopes"])
    OA = {"Authorization": "Bearer " + data.decode()}
    s.req("old docs empty", "GET", "/document-storage/json/2/docs", headers=OA)
    old_id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"
    s.req("old upload request garbage", "PUT", "/document-storage/json/2/upload/request", body="{", headers=OA, mode="status")
    st, h, data = s.req("old upload request", "PUT", "/document-storage/json/2/upload/request", body=[{"ID": old_id, "Type": "DocumentType", "Version": 1}], headers=OA)
    put = json.loads(data)[0]["BlobURLPut"]
    zbuf = io.BytesIO()
    with zipfile.ZipFile(zbuf, "w") as z:
        z.writestr(old_id + ".content", json.dumps({"fileType": "pdf", "pages": []}))
        z.writestr(old_id + ".pdf", PDF)
    s.req("old put zip", "PUT", put[put.index("/storage/"):], body=zbuf.getvalue())
    s.req("old update status", "PUT", "/document-storage/json/2/upload/update-status", body=[{"ID": old_id, "Parent": "", "VissibleName": "Old Doc", "Type": "DocumentType", "Version": 1, "ModifiedClient": "2024-01-02T03:04:05.000000Z"}], headers=OA)
    s.req("old docs", "GET", "/document-storage/json/2/docs", headers=OA)
    st, h, data = s.req("old docs with blob", "GET", "/document-storage/json/2/docs?withBlob=true&doc=" + old_id, headers=OA)
    get = json.loads(data)[0]["BlobURLGet"]
    st, h, data = s.req("old get zip", "GET", get[get.index("/storage/"):], mode="status")
    s.note("old zip roundtrip", data == zbuf.getvalue())
    s.req("old docs unknown id", "GET", "/document-storage/json/2/docs?doc=nope", headers=OA)
    st, h, data = s.req("old tree", "GET", "/ui/api/documents", headers=OW, mode="status")
    s.note("old tree", tree_names(json.loads(data)["Entries"]))
    body, mh = multipart([("parent", "root")], [("file", "Old Upload.pdf", "application/pdf", PDF)])
    st, h, data = s.req("old ui upload", "POST", "/ui/api/documents/upload", body=body, headers=dict(OW, **mh), mode="shape")
    old_up = json.loads(data)[0]["ID"]
    st, h, data = s.req("old ui folder", "POST", "/ui/api/folders", body={"name": "Old Folder", "parentId": ""}, headers=OW, mode="shape")
    s.req("old ui rename", "PUT", "/ui/api/documents", body={"documentId": old_up, "name": "Old Renamed", "parentId": json.loads(data)["ID"]}, headers=OW)
    st, h, data = s.req("old tree after edits", "GET", "/ui/api/documents", headers=OW, mode="status")
    s.note("old tree after edits", tree_names(json.loads(data)["Entries"]))
    st, h, data = s.req("old docs after edits", "GET", "/document-storage/json/2/docs", headers=OA, mode="status")
    s.note("old docs after edits", sorted((d["VissibleName"], d["Type"], d["Version"], d["Success"], bool(d["Parent"])) for d in json.loads(data)))
    st, h, data = s.req("old download pdf", "GET", "/ui/api/documents/" + old_up, headers=OW, mode="status")
    s.note("old pdf without ink is the original", data == PDF)
    s.req("old delete", "PUT", "/document-storage/json/2/delete", body=[{"ID": old_id, "Version": 1}, {"ID": "nope", "Version": 1}], headers=OA)
    s.req("old ui delete", "DELETE", "/ui/api/documents/" + old_up, headers=OW)
    st, h, data = s.req("old docs after delete", "GET", "/document-storage/json/2/docs", headers=OA, mode="status")
    s.note("old docs after delete", sorted(d["VissibleName"] for d in json.loads(data)))
    return s.log


# Steps where the Rust server differs from the Go reference on purpose (each one is a fixed bug).
KNOWN = {
    "download pdf": "Go fails the export when .content has a float textScale (upstream PR #499)",
    "pdf without ink is the original": "same as above",
    "tree after edits": "Go reports the file name as the document type of ui uploads",
    "tree after extension": "Go reports the file name as the document type of ui uploads",
    "account after edits": "Go leaves a stale .metadata size in the index after a rename",
    "web token has iat": "the web ui's token carries an issue time, so a password change or a demotion ends the sessions issued before it",
    "device token has iat": "device tokens carry an issue time, needed to revoke them (upstream PR #517)",
    "user token after unpair": "unpairing revokes the device token (upstream PR #517, issue #502)",
    "user token of an unpaired device": "the user tokens of an unpaired device end with it",
    "doc v2 options": "the CORS preflight is answered without a token (upstream issue #384)",
    "email unconfigured": "an email without email set up is refused (400): the tablet retries a 500 for ever",
    "check files": "missing files are reported, with the crc32c header the tablet verifies",
    "put root gen 0": "the v3 root replies carry the crc32c header the tablet verifies",
    "put root gen 1": "same as above",
    "root v3": "same as above",
    "root after edits": "same as above",
    "integration create": "passwords and tokens are not sent back to the web ui, only whether one is set",
    "integration create ics": "same as above",
    "integration get": "same as above",
    "integration update": "same as above; a password left empty keeps the saved one",
    "integration list (ui)": "same as above",
    "integration unknown": "a storage integration the account does not have is a 404, not a 500: the tablet asks for one it still lists after it was removed",
    "tree after delete": "a root the server writes gives every document the sum of its files as its size, which the reMarkable checks; the scenario's tablet wrote the PDF's size",
}


def run(base):
    """The scenario's log; a crash (unexpected response) is reported with the steps leading to it."""
    log = []
    try:
        scenario(base, log)
    except Exception as e:
        print("scenario stopped on %s: %r" % (base, e))
        for r in log[-4:]:
            print("   ", json.dumps(r, sort_keys=True)[:600])
        log.append({"name": "CRASH", "value": repr(e)})
    return log


def snapshot(base):
    """What an account looks like through the api: used to check that each server reads the other's data directory."""
    s = Session(base, [])
    out = {}
    for user, pw in (("test", "testpass"), ("old", "oldpass")):
        st, h, data = s.req("login", "POST", "/ui/api/login", body={"email": user, "password": pw})
        if st != 200:
            out[user] = "login failed %d" % st
            continue
        W = {"Authorization": "Bearer " + data.decode()}
        st, h, data = s.req("tree", "GET", "/ui/api/documents", headers=W)
        t = json.loads(data)
        st, h, code = s.req("code", "GET", "/ui/api/newcode", headers=W)
        st, h, dev = s.req("pair", "POST", "/token/json/2/device/new", body={"code": json.loads(code), "deviceDesc": "x", "deviceID": "snap"})
        st, h, usr = s.req("usr", "POST", "/token/json/2/user/new", headers={"Authorization": "Bearer " + dev.decode()})
        A = {"Authorization": "Bearer " + usr.decode()}
        st, h, root = s.req("root", "GET", "/sync/v3/root", headers=A)
        st, h, docs = s.req("docs", "GET", "/document-storage/json/2/docs", headers=A)
        out[user] = {
            "tree": [tree_names(t["Entries"]), tree_names(t["Trash"])],
            "root": json.loads(root) if st == 200 and root.startswith(b"{") else root.decode()[:80],
            "legacy docs": sorted(d["VissibleName"] for d in json.loads(docs)),
        }
    st, h, data = s.req("users", "GET", "/ui/api/users", headers=W)
    return json.dumps(out, sort_keys=True, indent=1)


def main():
    if sys.argv[1] == "--snapshot":
        print(snapshot(sys.argv[2]))
        return
    a, b = sys.argv[1], sys.argv[2]
    la, lb = run(a), run(b)
    diffs = 0
    for i in range(max(len(la), len(lb))):
        x = la[i] if i < len(la) else None
        y = lb[i] if i < len(lb) else None
        if x != y:
            name = (x or y)["name"]
            if name in KNOWN:
                print("known difference at step %d: %s (%s)" % (i, name, KNOWN[name]))
                continue
            diffs += 1
            print("DIFF at step %d: %s" % (i, name))
            print("   A:", json.dumps(x, sort_keys=True)[:900])
            print("   B:", json.dumps(y, sort_keys=True)[:900])
    print("%d steps compared, %d differences" % (max(len(la), len(lb)), diffs))
    if "-v" in sys.argv:
        for r in lb:
            print(json.dumps(r, sort_keys=True)[:300])
    sys.exit(1 if diffs else 0)


if __name__ == "__main__":
    main()
