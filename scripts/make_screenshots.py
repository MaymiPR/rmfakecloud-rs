#!/usr/bin/env python3
"""Makes docs/screenshots/ from a running server with sample content.

    python3 scripts/make_screenshots.py [server binary]

Starts the server (default target/release/rmfakecloud, built with the web ui) on an empty data directory in a
temporary folder, fills it through the web ui's api with sample documents and a paired device, and takes the
screenshots the README and the documents show, in headless Chrome. Needs the Python packages playwright and fpdf2
and a Chrome on the machine. The notebooks are built from the sample pages in tests/fixtures/rm6 (rmc's test
suite, MIT); the PDFs are written here. Nothing of a real installation is used.
"""
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
import uuid
import zipfile

from fpdf import FPDF
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "docs", "screenshots")
FIXTURES = os.path.join(ROOT, "tests", "fixtures", "rm6")
BIN = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "target", "release", "rmfakecloud")
PORT = 3977
BASE = f"http://localhost:{PORT}"
SIZE = {"width": 1280, "height": 760}
# the Chrome on the machine; BROWSER_CHANNEL=msedge takes Edge, which is the same engine
CHANNEL = os.environ.get("BROWSER_CHANNEL", "chrome")


def notebook(name, page, template):
    """An .rmdoc holding one page of a sample notebook."""
    doc, pid = str(uuid.uuid4()), str(uuid.uuid4())
    content = {
        "cPages": {"pages": [{"id": pid, "idx": {"timestamp": "1:2", "value": "ba"}, "template": {"timestamp": "1:1", "value": template}}]},
        "fileType": "notebook", "formatVersion": 2, "orientation": "portrait", "pageCount": 1,
    }
    meta = {"visibleName": name, "type": "DocumentType", "parent": "", "lastModified": str(int(time.time() * 1000))}
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr(f"{doc}.content", json.dumps(content))
        z.writestr(f"{doc}.metadata", json.dumps(meta))
        with open(os.path.join(FIXTURES, page), "rb") as f:
            z.writestr(f"{doc}/{pid}.rm", f.read())
    return buf.getvalue()


def pdf(title, paragraphs, pages=1):
    """A plain text PDF."""
    p = FPDF(format="A5")
    p.set_margins(16, 18)
    for n in range(pages):
        p.add_page()
        p.set_font("Helvetica", "B", 17)
        p.multi_cell(0, 9, title if n == 0 else f"{title} (continued)")
        p.ln(3)
        p.set_font("Helvetica", "", 10.5)
        for text in paragraphs:
            p.multi_cell(0, 5.6, text)
            p.ln(2.5)
    return bytes(p.output())


LOREM = [
    "A plain sample page. The server keeps the file as it was uploaded and draws the notes written on the tablet "
    "over it when the document is opened in the browser or downloaded as a PDF.",
    "Paragraphs, headings and page numbers come from the PDF itself; nothing here is changed by the sync.",
    "Notes on a page stay on that page, also when pages are added or removed on the tablet.",
]


class Api:
    def __init__(self):
        self.cookie = ""

    def call(self, method, path, body=None, raw=None, ctype=None):
        data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
        req = urllib.request.Request(BASE + path, data=data, method=method)
        if self.cookie:
            req.add_header("Cookie", self.cookie)
        # the web ui's own header: the server takes a change signed in by the cookie only with it or with JSON
        req.add_header("X-RM-Request", "screenshots")
        if data is not None:
            req.add_header("Content-Type", ctype or "application/json")
        with urllib.request.urlopen(req) as r:
            got = r.read()
            for h in r.headers.get_all("Set-Cookie") or []:
                self.cookie = h.split(";")[0]
            return got

    def login(self, user, password):
        self.call("POST", "/ui/api/login", {"email": user, "password": password})

    def folder(self, name, parent="root"):
        return json.loads(self.call("POST", "/ui/api/folders", {"name": name, "parentId": parent}))["ID"]

    def upload(self, name, data, parent="root"):
        boundary = uuid.uuid4().hex
        ctype = "application/pdf" if name.endswith(".pdf") else "application/zip"
        body = (f"--{boundary}\r\nContent-Disposition: form-data; name=\"parent\"\r\n\r\n{parent}\r\n"
                f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n"
                f"Content-Type: {ctype}\r\n\r\n").encode() + data + f"\r\n--{boundary}--\r\n".encode()
        self.call("POST", "/ui/api/documents/upload", raw=body, ctype=f"multipart/form-data; boundary={boundary}")

    def find(self, name):
        tree = json.loads(self.call("GET", "/ui/api/documents"))
        stack = list(tree["Entries"])
        while stack:
            e = stack.pop()
            if e["name"] == name:
                return e["id"]
            stack.extend(e.get("children") or [])
        raise KeyError(name)


def fill(api):
    reading, work = api.folder("Reading"), api.folder("Work")
    api.folder("Journal")
    api.upload("Meeting notes.rmdoc", notebook("Meeting notes", "keyboard-checkboxes-and-bullets.rm", "P Lines medium"), work)
    api.upload("Pen samples.rmdoc", notebook("Pen samples", "writing_tools.rm", "P Lines medium"))
    api.upload("Sketches.rmdoc", notebook("Sketches", "layers.stroke.rm", "P Grid medium"))
    api.upload("Field guide.pdf", pdf("Field guide", LOREM, 3), reading)
    api.upload("Reading list.pdf", pdf("Reading list", LOREM))
    api.upload("Quarterly report.pdf", pdf("Quarterly report", LOREM, 4))
    api.upload("Old draft.pdf", pdf("Old draft", LOREM))
    api.upload("Recipes.pdf", pdf("Recipes", LOREM, 2))
    # a tablet, paired with a one-time code the way a reMarkable does it, then named in the web ui
    code = json.loads(api.call("GET", "/ui/api/newcode"))
    api.call("POST", "/token/json/2/device/new", {"code": code, "deviceDesc": "remarkable", "deviceID": "RM-EXAMPLE-0001"})
    api.call("PATCH", "/ui/api/devices/RM-EXAMPLE-0001", {"name": "Paper Pro Move"})
    api.call("POST", f"/ui/api/documents/{api.find('Recipes')}/archive")
    api.call("PATCH", f"/ui/api/documents/{api.find('Old draft')}/parent", {"parent": "trash"})
    api.call("POST", "/ui/api/users", {"userid": "alex", "email": "alex@example.com", "newPassword": "example-pass"})


def sample_obsidian(now):
    """What /ui/api/obsidian answers for a connected vault: sample names only."""
    return {
        "connected": True, "busy": False, "error": None, "heartbeat": "",
        "vault": {"database": "notes", "address": "https://couch.example.com", "encrypted": True, "hiddenPaths": False},
        "switch": {"url": "https://cloud.example.com/obsidian", "token": True, "lastAsked": {"at": now - 180, "what": "switch to a notebook"}},
        "settings": {"paused": False, "conflicts": {"mode": "join"}, "pdf": {"textSize": "medium"}, "ink": {"bringBack": True},
                     "notebooks": {"writeBack": True, "pageImages": True}, "display": {"remarkableNumbers": False},
                     "deletions": {"removal": "trash", "agreed": False, "copyDeleted": "keep"}},
        "folders": {"send": [{"path": "", "on": False, "own": False}, {"path": "Projects", "on": True, "own": True}, {"path": "Reading", "on": True, "own": True}],
                    "import": [{"path": "", "on": True, "own": True}, {"path": "Work", "on": True, "own": True}]},
        "sent": [{"note": "Projects/Garden plan.md", "path": "Obsidian/Projects/Garden plan", "notebook": False},
                 {"note": "Reading/Book notes.md", "path": "Obsidian/Reading/Book notes", "notebook": True}],
        "status": {"version": 1, "ok": True, "paused": False, "server": "rmfakecloud-rs", "time": time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(now - 120)),
                   "counts": {"notebooks": 4, "notes": 12, "asNotebook": 1}, "trashDays": 30, "trash": [], "notSynced": [], "conflicts": [],
                   "log": ["09:12:04 Sent: Projects/Garden plan.md", "09:14:31 Brought in: Meeting notes, 3 pages", "09:20:10 Sent: Reading/Book notes.md"]},
    }


def sample_paprika(now):
    """What /ui/api/paprika answers for a connected account: sample names only."""
    return {
        "connected": True, "email": "cook@example.com", "token": True, "url": "https://cloud.example.com/paprika", "interval": 60, "idle": 900,
        "heartbeat": "",
        "status": {"loaded": True, "checked": now - 40, "pausedUntil": 0, "waiting": 0, "appOpen": True, "appSeen": now - 20, "error": None,
                   "pantry": 42, "lists": [{"name": "Groceries", "toBuy": 7}, {"name": "Costco", "toBuy": 3}]},
    }


def shoot_integrations(page):
    """The connections with a page of their own. A vault and a Paprika account are not at hand here, so the two
    answers the pages read are sample ones; the pages themselves are the server's."""
    now = time.time()
    for path, body in (("obsidian", sample_obsidian(now)), ("paprika", sample_paprika(now))):
        page.route(f"**/ui/api/{path}", lambda route, *, body=body: route.fulfill(status=200, content_type="application/json", body=json.dumps(body)))
    page.goto(BASE + "/connections")
    page.get_by_text("Obsidian").first.wait_for()
    page.wait_for_timeout(600)
    save(page, "integrations.png")
    page.goto(BASE + "/connections/obsidian")
    page.get_by_role("heading", name="Obsidian").first.wait_for()
    page.wait_for_timeout(1200)
    save(page, "obsidian.png")
    page.goto(BASE + "/connections/paprika")
    page.get_by_role("heading", name="Paprika").first.wait_for()
    page.wait_for_timeout(1200)
    save(page, "paprika.png")
    for path in ("obsidian", "paprika"):
        page.unroute(f"**/ui/api/{path}")


def sample_tablet(now):
    """What the tablet's page reads for a linked tablet: sample names only."""
    iso = lambda t: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t))
    link = {"device": "RM-EXAMPLE-0001", "reach": "ok", "linked": True, "unpaired": False, "current": True, "version": "3.29.1.0",
            "product": "reMarkable Paper Pro Move", "tripletap": "", "obsidian": "", "paprika": "", "pairing": None, "pairExpired": False,
            "updates": 0, "tested": True, "fits": True, "pieces": {}, "configs": {}, "system": {},
            "keepAwake": {"on": False, "awake": False, "at": 0, "pen": "", "error": "", "heldUntil": 0}}
    ready = {"reachable": True, "lastSeen": iso(now - 60), "battery": {"percent": 64, "charging": False},
             "restarts": {"count": 0, "windowMin": 10, "nextOkAt": None}, "busy": None, "goodTime": True, "reason": "Now is a good time for changes."}
    events = [{"at": iso(now - 600), "kind": "sync", "title": "Synced 3 documents", "cause": "They changed on the tablet.", "mood": "ok"},
              {"at": iso(now - 7200), "kind": "backup", "title": "Backed up", "cause": "Every night at 3.", "mood": "ok"},
              {"at": iso(now - 86400), "kind": "mods", "title": "Updated AppLoad", "cause": "You pressed Update.", "mood": "ok"}]
    return link, ready, events


def shoot_tablet(page):
    """A tablet's Overview tab. The server reaches a tablet over SSH, which is not at hand here, so what the page reads
    about the tablet is a sample answer; the page itself is the server's."""
    link, ready, events = sample_tablet(time.time())
    answer = lambda body: lambda route: route.fulfill(status=200, content_type="application/json", body=json.dumps(body))
    page.route("**/ui/api/tablets", lambda route: answer({"links": [link]})(route) if route.request.method == "GET" else route.continue_())
    page.route("**/ui/api/tablets/RM-EXAMPLE-0001/readiness", answer(ready))
    page.route("**/ui/api/tablets/RM-EXAMPLE-0001/events**", answer(events))
    page.route("**/ui/api/tablets/RM-EXAMPLE-0001/update-plan**", answer({"plan": {"id": "none", "steps": [], "breaks": [], "notes": []}, "run": None}))
    page.goto(BASE + "/tablet/RM-EXAMPLE-0001")
    page.wait_for_selector(".tablet-overview")
    page.wait_for_timeout(1200)
    save(page, "tablet.png")
    for path in ("", "/RM-EXAMPLE-0001/readiness", "/RM-EXAMPLE-0001/events**", "/RM-EXAMPLE-0001/update-plan**"):
        page.unroute("**/ui/api/tablets" + path)


def save(page, name):
    path = os.path.join(OUT, name)
    page.screenshot(path=path)
    # fewer colours make a much smaller file; screenshots of a ui lose nothing visible
    Image.open(path).convert("RGB").quantize(colors=256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(path, optimize=True)
    print(f"{name}: {os.path.getsize(path) // 1024} KB")


def shoot(page):
    def row(name):
        return page.locator(".doc-row", has_text=name).first

    page.goto(BASE + "/documents")
    page.wait_for_selector(".doc-row:has-text('Pen samples')")
    page.wait_for_timeout(400)
    save(page, "hero.png")

    # files dragged in from the computer onto the Reading folder
    page.evaluate("""() => {
        const dt = new DataTransfer();
        dt.items.add(new File(['%PDF-1.4'], 'Article.pdf', {type: 'application/pdf'}));
        const row = [...document.querySelectorAll('.doc-row')].find(r => r.innerText.includes('Reading'));
        for (const t of ['dragenter', 'dragover']) row.dispatchEvent(new DragEvent(t, {bubbles: true, cancelable: true, dataTransfer: dt}));
    }""")
    page.wait_for_selector(".drop-hint")
    page.wait_for_timeout(200)
    save(page, "upload-to-folder.png")
    page.reload()
    page.wait_for_selector(".doc-row:has-text('Pen samples')")

    row("Quarterly report").locator("input[type=checkbox]").check()
    row("Reading list").locator("input[type=checkbox]").check()
    page.locator(".docs-bar").get_by_role("button", name="Download").click()
    page.locator("dialog").get_by_role("button", name="PDF").wait_for()
    page.wait_for_timeout(300)
    save(page, "download.png")
    page.keyboard.press("Escape")
    page.reload()

    row("Pen samples").get_by_role("link").click()
    page.wait_for_selector(".desk canvas")
    page.wait_for_timeout(1500)
    save(page, "reader.png")

    page.goto(BASE + "/documents")
    row("Work").get_by_role("link").click()
    row("Meeting notes").get_by_role("link").click()
    page.wait_for_selector(".desk canvas")
    page.wait_for_timeout(1500)
    save(page, "reader-text.png")

    page.goto(BASE + "/settings/devices")
    page.wait_for_selector(".device-row:has-text('Paper Pro Move')")
    page.wait_for_timeout(300)
    save(page, "devices.png")

    page.goto(BASE + "/activity")
    page.wait_for_selector("text=Uploaded")
    save(page, "activity.png")

    page.goto(BASE + "/archive")
    page.wait_for_selector(".k-row:has-text('Recipes')")
    save(page, "archive.png")

    page.goto(BASE + "/settings/users")
    page.wait_for_selector("tr:has-text('alex')")
    save(page, "users.png")

    shoot_integrations(page)
    shoot_tablet(page)

    page.evaluate("() => { localStorage.setItem('theme', 'dark'); }")
    page.goto(BASE + "/documents")
    page.wait_for_selector(".doc-row:has-text('Pen samples')")
    page.wait_for_timeout(400)
    save(page, "hero-dark.png")

    page.set_viewport_size({"width": 390, "height": 760})
    page.evaluate("() => { localStorage.setItem('theme', 'light'); }")
    page.reload()
    page.wait_for_selector(".doc-row:has-text('Pen samples')")
    page.wait_for_timeout(300)
    save(page, "phone.png")


def main():
    os.makedirs(OUT, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        env = dict(os.environ, JWT_SECRET_KEY="screenshots-only-key-of-at-least-32-bytes", LISTEN_ADDRESS="127.0.0.1", DATADIR=os.path.join(work, "data"), PORT=str(PORT),
                   MQTT_PORT=str(PORT + 1000), STORAGE_URL=BASE)
        # the first account made beforehand, as an administrator would on the command line
        subprocess.run([BIN, "setuser", "-u", "demo", "-p", "example-pass", "-a"], env=env, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        server = subprocess.Popen([BIN], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(50):
                try:
                    urllib.request.urlopen(BASE + "/health")
                    break
                except OSError:
                    time.sleep(0.2)
            api = Api()
            api.login("demo", "example-pass")
            fill(api)
            with sync_playwright() as p:
                browser = p.chromium.launch(channel=CHANNEL, headless=True, args=["--no-sandbox"])
                page = browser.new_page(viewport=SIZE)
                page.goto(BASE + "/login")
                page.locator("#username").fill("demo")
                page.locator("#password").fill("example-pass")
                page.locator("button[type=submit]").click()
                page.wait_for_selector("text=My files")
                shoot(page)
                browser.close()
        finally:
            server.terminate()
            server.wait()
    assert not [f for f in os.listdir(OUT) if re.search(r"\s", f)]


if __name__ == "__main__":
    main()
