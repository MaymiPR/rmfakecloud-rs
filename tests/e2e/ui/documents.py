# Documents: folders, upload, rename, move, search, the reader and the trash.
# Run by ui.py in one namespace with the other areas, in its order: what an area before this one set up is here.

# folders open by link, the breadcrumb leads back
row("Books").get_by_role("link").click()
page.wait_for_selector("text=This folder is empty", timeout=15000)
page.get_by_role("button", name="New folder").click()
page.locator("dialog input[type=text]").fill("Inner")
page.get_by_role("button", name="Create folder").click()
page.wait_for_selector(".doc-row:has-text('Inner')", timeout=15000)
check(True, "a folder is created inside the open folder")
page.locator(".crumbs").get_by_role("link", name="My files").click()
page.wait_for_selector(".doc-row:has-text('paper')", timeout=15000)
# a folder made at the top level is in My files, with no parent, and not in the trash
page.get_by_role("button", name="New folder").click()
page.locator("dialog input[type=text]").fill("Top shelf")
page.get_by_role("button", name="Create folder").click()
page.wait_for_selector(".doc-row:has-text('Top shelf')", timeout=15000)
listed = page.evaluate("async () => await (await fetch('/ui/api/documents')).json()")
check([e["name"] for e in listed["Entries"]].count("Top shelf") == 1 and all(e["name"] != "Top shelf" for e in listed["Trash"]),
      "a folder is created at the top level, not in the trash")
top = next(e["id"] for e in listed["Entries"] if e["name"] == "Top shelf")
page.evaluate("async (id) => { await fetch('/ui/api/documents/' + id + '/parent', {method: 'PATCH', headers: {'content-type': 'application/json'}, body: JSON.stringify({parent: 'root'})}); }", top)
moved = page.evaluate("async () => await (await fetch('/ui/api/documents')).json()")
check(any(e["name"] == "Top shelf" for e in moved["Entries"]), "moving to \"root\" keeps a folder at the top level")
page.request.delete(base + "/ui/api/documents/" + top, headers=OWN_PAGE)
page.reload()
page.wait_for_selector(".doc-row:has-text('paper')", timeout=15000)

# upload through the file chooser into the open folder
with page.expect_file_chooser() as chooser:
    page.get_by_role("button", name="Upload").click()
chooser.value.set_files({"name": "Chosen.pdf", "mimeType": "application/pdf", "buffer": b"%PDF-1.4 chosen"})
page.wait_for_selector(".doc-row:has-text('Chosen')", timeout=15000)
check(True, "the Upload button uploads into the open folder")

# files dragged in from the computer: onto a folder row they go into that folder, elsewhere into the open one
drop_file = """([selector, name]) => {
    const dt = new DataTransfer();
    dt.items.add(new File(['%PDF-1.4 dropped'], name, {type: 'application/pdf'}));
    const el = selector ? [...document.querySelectorAll('.doc-row')].find(r => r.innerText.includes(selector)) : document.querySelector('.page');
    for (const type of ['dragenter', 'dragover', 'drop'])
        el.dispatchEvent(new DragEvent(type, {bubbles: true, cancelable: true, dataTransfer: dt}));
}"""
page.evaluate(drop_file, ["Books", "Into-folder.pdf"])
page.wait_for_selector("text=Uploaded 1 document to \"Books\"", timeout=15000)
check(page.locator(".doc-row", has_text="Into-folder").count() == 0, "a file dropped on a folder row is not put in the open folder")
page.evaluate(drop_file, ["", "Into-open.pdf"])
page.wait_for_selector(".doc-row:has-text('Into-open')", timeout=15000)
check(True, "a file dropped elsewhere goes into the open folder")
row("Books").get_by_role("link").click()
page.wait_for_selector(".doc-row:has-text('Into-folder')", timeout=15000)
check(True, "a file dropped on a folder row goes into that folder")
page.locator(".crumbs").get_by_role("link", name="My files").click()
page.wait_for_selector(".doc-row:has-text('paper')", timeout=15000)

# rename, move, search
bar_action("paper", "Rename")
box = page.locator("dialog input[type=text]")
box.fill("renamed in the browser")
box.press("Enter")
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "rename dialog renames the document")
bar_action("Chosen", "Move")
page.locator("dialog label", has_text="Books").first.click()
page.get_by_role("button", name="Move here").click()
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('Chosen'))", timeout=15000)
check(True, "move dialog moves the document out of the list")
page.get_by_label("Search all documents").fill("chos")
page.wait_for_selector(".doc-row:has-text('Chosen')", timeout=15000)
check(page.locator(".doc-row").count() == 1, "search finds documents in other folders")
# search looks in the text of notebooks too, and a match opens the notebook at its page
import io, os, zipfile
nb = "5e5e5e5e-0000-4000-8000-00000000e2e6"
buf = io.BytesIO()
with zipfile.ZipFile(buf, "w") as z:
    z.writestr(nb + ".metadata", '{"visibleName": "Typed in the browser", "type": "DocumentType", "parent": ""}')
    z.writestr(nb + ".content", '{"fileType": "notebook", "formatVersion": 2, "cPages": {"pages": [{"id": "p1"}]}}')
    with open(os.path.join(os.path.dirname(__file__), "..", "fixtures", "rm6", "Bold_Heading_Bullet_Normal.rm"), "rb") as f:
        z.writestr(nb + "/p1.rm", f.read())
page.request.post(base + "/ui/api/documents/upload", headers=OWN_PAGE, multipart={"parent": "root", "file": {"name": "Typed in the browser.rmdoc", "mimeType": "application/zip", "buffer": buf.getvalue()}})
# the text is indexed in the background: wait until the index has it
for _ in range(60):
    hits = page.request.get(base + "/ui/api/search?q=alphabet")
    if hits.ok and hits.json().get("documents"):
        break
    page.wait_for_timeout(500)
page.get_by_label("Search all documents").fill("alphabet")
page.wait_for_selector(".text-hits", timeout=15000)
check("found in the text of 1 document" in page.inner_text(".text-hits").lower() and "Page 1" in page.inner_text(".text-hits"), "search lists the notebook whose text holds the word")
check(page.locator(".text-hits .hit-text b").first.inner_text().lower() == "alphabet", "the match is marked in its line")
page.locator(".text-hits .hit").first.click()
page.wait_for_selector(".reader, .page-reader, canvas", timeout=15000)
check("?page=1" in page.url, "a match opens the notebook at its page")
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('Typed in the browser')", timeout=15000)
# uploading it again replaces it: the new copy goes in first, and only then the old one to the trash
def choose_rmdoc():
    with page.expect_file_chooser() as chooser:
        page.get_by_role("button", name="Upload").click()
    chooser.value.set_files({"name": "Typed in the browser.rmdoc", "mimeType": "application/zip", "buffer": buf.getvalue()})
    page.locator("dialog[open]").get_by_text("goes to the trash").wait_for(timeout=15000)
def failed_copy(route):
    # the first upload is the plain one (the server answers 409); the copy fails
    if "copy" in (route.request.post_data_buffer or b"").decode("latin-1"):
        route.fulfill(status=500, content_type="application/json", body='{"error": "disk full"}')
    else:
        route.continue_()
page.route("**/ui/api/documents/upload", failed_copy)
choose_rmdoc()
page.locator("dialog[open]").get_by_role("button", name="Replace").click()
page.wait_for_selector("text=the one in the cloud is unchanged", timeout=15000)
page.unroute("**/ui/api/documents/upload")
tree = page.evaluate("async () => await (await fetch('/ui/api/documents')).json()")
check([e["id"] for e in tree["Entries"] if e["name"] == "Typed in the browser"] == [nb] and not any(e["name"] == "Typed in the browser" for e in tree.get("Trash") or []),
      "a replace whose upload fails leaves the old document where it was")
choose_rmdoc()
page.locator("dialog[open]").get_by_role("button", name="Replace").click()
# the page uploads the copy and then moves the old one: wait for both before leaving the page
for _ in range(60):
    tree = page.request.get(base + "/ui/api/documents").json()
    if any(e["id"] == nb for e in tree.get("Trash") or []) and any(e["name"] == "Typed in the browser" and e["id"] != nb for e in tree["Entries"]):
        break
    page.wait_for_timeout(250)
check(any(e["id"] == nb for e in tree.get("Trash") or []) and any(e["name"] == "Typed in the browser" and e["id"] != nb for e in tree["Entries"]),
      "a replace uploads the new copy and moves the old document to the trash: %s" % {k: [(e.get("id", "")[:8], e.get("name")) for e in tree.get(k) or []] for k in ("Entries", "Trash")})
page.goto(base + "/trash")
# Delete forever can not be undone: its button waits for the tick, as the plug-in's does
def delete_forever():
    dialog = page.locator("dialog[open]")
    dialog.locator(".k-require input[type=checkbox]").check()
    dialog.get_by_role("button", name="Delete forever").click()

bar_action("Typed in the browser", "Delete forever")
waits = page.locator("dialog[open]").get_by_role("button", name="Delete forever").is_disabled()
asked = page.locator("dialog[open]").inner_text()
check(waits and "This can not be undone" in asked, "Delete forever waits for the tick that it can not be undone: %r" % asked)
delete_forever()
page.wait_for_selector("text=The trash is empty", timeout=15000)
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('Typed in the browser')", timeout=15000)
bar_action("Typed in the browser", "Trash")
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('Typed in the browser'))", timeout=15000)
page.goto(base + "/trash")
bar_action("Typed in the browser", "Delete forever")
delete_forever()
page.wait_for_selector("text=The trash is empty", timeout=15000)
page.goto(base + "/documents")
page.wait_for_selector(".doc-row", timeout=15000)
# the list is the kit's rows, folders first; one Sort by choice orders the rest: Name, Changed or Size
names = lambda: page.locator(".doc-row .t").all_inner_texts()
docs_only = lambda: [n for n, f in zip(names(), page.locator(".doc-row").evaluate_all("rs => rs.map(r => r.classList.contains('is-folder'))")) if not f]
folders_first = lambda: page.locator(".doc-row").evaluate_all("rs => { const f = rs.map(r => r.classList.contains('is-folder')); return f.indexOf(false) < 0 || !f.slice(f.indexOf(false)).includes(true); }")
before = docs_only()
check(page.locator(".docs-list .doc-row.k-row").count() == len(names()) and page.locator(".docs-list table").count() == 0 and before == sorted(before, key=str.lower) and folders_first(),
      "My files lists kit rows, no table, folders first and then by name: %s" % before)
sort_by = lambda label: (page.get_by_role("button", name=re.compile("^Sort by")).click(), page.get_by_role("option", name=label, exact=True).click(),
                         page.wait_for_function("(l) => document.querySelector('.docs-bar-end .select').innerText.trim() === l", arg=label, timeout=5000))
sort_by("Size")
check(folders_first() and sorted(docs_only()) == sorted(before), "Sort by Size keeps every row and the folders first: %s" % docs_only())
sort_by("Files")
check(folders_first() and sorted(docs_only()) == sorted(before), "Sort by Files keeps every row and the folders first: %s" % docs_only())
sort_by("Name")
check(docs_only() == before, "Sort by Name puts the names back in order")
# Reverse the order turns the list round, folders still first, and a second press turns it back
reverse = page.get_by_role("button", name="Reverse the order")
check(reverse.get_attribute("aria-pressed") == "false", "Reverse the order is not pressed while the list runs its own way")
reverse.click()
page.wait_for_function("() => document.querySelector('button[aria-label=\"Reverse the order\"]').getAttribute('aria-pressed') === 'true'", timeout=5000)
check(docs_only() == before[::-1] and folders_first(), "Reverse the order puts the names from Z, folders still first: %s" % docs_only())
reverse.click()
page.wait_for_function("() => document.querySelector('button[aria-label=\"Reverse the order\"]').getAttribute('aria-pressed') === 'false'", timeout=5000)
check(docs_only() == before, "a second press puts them back from A")
reverse.click()
sort_by("Changed")
check(reverse.get_attribute("aria-pressed") == "false", "a new Sort by starts its own way again, newest first")
sort_by("Name")
# a library a device sent that the server holds back: one notice with the numbers and the two answers. Keep asks
# nothing; Take names the numbers again before anything changes. The server's answers are stood in for here.
check(page.locator(".held-library").count() == 0, "no notice while no library is held")
held = {"held": {"before": 40, "after": 2, "since": "2026-01-01T00:00:00Z"}}
held_asked = []
def answer_held(r):
    held_asked.append((r.request.method, r.request.url.split("/ui/api/")[1]))
    if r.request.method == "POST":
        held["held"] = None
        return r.fulfill(status=200, content_type="application/json", body="{}")
    r.fulfill(status=200, content_type="application/json", body=json.dumps(held))
page.route("**/ui/api/root/held**", answer_held)
page.reload()
notice = page.locator(".held-library")
notice.wait_for(timeout=15000)
check("A device sent a library with 2 of 40 documents. Take it, or keep the library?" in notice.inner_text(), "the notice says how many documents the sent library has: %s" % notice.inner_text())
notice.get_by_role("button", name="Take").click()
asks = page.locator("dialog").inner_text()
check("From 40 documents to 2" in asks and ("POST", "root/held/allow") not in held_asked, "Take names the numbers and changes nothing before the answer: %s" % asks)
page.locator("dialog").get_by_role("button", name="Cancel").click()
notice.get_by_role("button", name="Keep").click()
page.wait_for_function("() => !document.querySelector('.held-library')", timeout=15000)
check(("POST", "root/held/keep") in held_asked and ("POST", "root/held/allow") not in held_asked, "Keep keeps the library and the notice goes: %s" % held_asked)
held["held"] = {"before": 40, "after": 2, "since": "2026-01-01T00:00:00Z"}
page.reload()
notice.wait_for(timeout=15000)
notice.get_by_role("button", name="Take").click()
check(page.locator("dialog[open]").get_by_role("button", name="Take it").is_disabled(), "Take it waits for the tick that it can not be undone")
page.locator("dialog[open] .k-require input[type=checkbox]").check()
page.locator("dialog[open]").get_by_role("button", name="Take it").click()
page.wait_for_function("() => !document.querySelector('.held-library')", timeout=15000)
check(("POST", "root/held/allow") in held_asked, "Take, once confirmed, takes the sent library: %s" % held_asked)
page.locator("dialog[open]").wait_for(state="detached", timeout=15000)
page.unroute("**/ui/api/root/held**")
page.wait_for_selector(".doc-row", timeout=15000)
page.get_by_label("Search all documents").fill("")

# the reader
workers = []
def note_worker(r):
    if "pdf.worker" in r.url:
        workers.append(r.url)
page.on("request", note_worker)
row("renamed in the browser").get_by_role("link").click()
page.wait_for_selector(".desk canvas", timeout=20000)
check(page.locator("dialog[open]").count() == 0, "a document opens in the reader, without asking the list's last question again")
w = page.request.get(workers[0]) if workers else None
check(w is not None and w.status == 200 and "javascript" in w.headers.get("content-type", ""),
      "the reader loads pdf.js's worker from a bundled file: %s" % workers[:1])
page.remove_listener("request", note_worker)
shot("reader")
check(page.locator(".reader-head .k-back").count() == 1 and page.locator(".reader-head h1").inner_text() == "renamed in the browser"
      and page.evaluate("""() => { const mid = (q) => { const r = document.querySelector(q).getBoundingClientRect(); return r.top + r.height / 2; };
          const m = [mid('.reader-head .k-back'), mid('.reader-head h1'), mid('.reader-head .docs-bar-acts .btn')];
          return Math.max(...m) - Math.min(...m) < 6 && document.querySelector('.reader-head').getBoundingClientRect().height < 72; }""")
      and not page.locator(".doc-tabs").is_visible(),
      "the reader puts the way back, the name and its tools on one line, and the Documents tabs give way to it")
tools = page.locator(".reader-head .docs-bar-acts > .btn, .reader-head .docs-bar-acts > .menu-wrap > .btn").evaluate_all("bs => bs.map(b => b.innerText.trim())")
check(tools == ["Download", "Rename", "Move", "Share", "Archive", "Trash"] and page.get_by_role("button", name="More actions").count() == 0,
      "the reader shows every action in one toolbar beside Download: %s" % tools)
fill = page.evaluate("""() => { const d = document.querySelector('.desk'), c = d.querySelector('canvas').getBoundingClientRect(), s = getComputedStyle(d);
    const w = d.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight), h = d.clientHeight - parseFloat(s.paddingTop) - parseFloat(s.paddingBottom);
    return Math.max(c.width / w, c.height / h); }""")
check(fill > 0.97, "the page fills the height or the width it has: %.2f" % fill)
check(page.locator(".reader-head h1").get_attribute("title") == "renamed in the browser", "a cut name shows whole on hover")
size = page.viewport_size
page.set_viewport_size({"width": 375, "height": 760})
page.wait_for_timeout(400)
dl = page.locator(".reader-head").get_by_role("button", name="Download")
check(dl.is_visible() and page.evaluate("document.documentElement.scrollWidth") <= 375, "on a phone the reader keeps Download beside the page turner, as an icon")
page.set_viewport_size(size)
page.set_viewport_size({"width": 800, "height": 720})
page.locator(".reader-head").get_by_role("button", name="More", exact=True).click()
check(page.get_by_role("menuitem", name="Trash").count() == 1 and page.locator(".reader-head").get_by_role("button", name="Download").is_visible(),
      "at half-screen the reader keeps Download and puts the rest in More")
page.keyboard.press("Escape")
page.set_viewport_size({"width": 1280, "height": 720})
page.get_by_role("link", name="Back to the folder").click()
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(page.locator(".doc-tabs").is_visible(), "the Documents tabs come back with the folder")

# trash and back
bar_action("renamed in the browser", "Trash")
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('renamed in the browser'))", timeout=15000)
page.locator(".doc-tabs").get_by_role("link", name="Trash").click()
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "a deleted document waits in the trash")
shot("trash")
page.set_viewport_size({"width": 375, "height": 800})
check("Deleted here or on the tablet" not in page.inner_text("main"), "the trash has no explaining line under its tab")
trash_bar = page.locator(".docs-bar-sizer > .btn").evaluate_all("bs => bs.map(b => b.textContent.trim() || b.getAttribute('aria-label'))")
check(page.evaluate("document.documentElement.scrollWidth") <= 375 and trash_bar == ["Restore", "Delete forever", "More"]
      and page.locator(".docs-bar-acts").get_by_role("button", name="Restore").is_visible(),
      "at 375 px the trash fits the width, with Restore and Delete forever (in More when narrow) and no Empty trash: %s" % trash_bar)
page.goto(base + "/documents")
page.get_by_role("button", name="New folder").wait_for(timeout=15000)
check(page.get_by_role("button", name="New folder").inner_text().strip() == "New folder" and page.evaluate("document.documentElement.scrollWidth") <= 375 and page.locator(".crumbs").count() == 0 and page.get_by_role("heading", name="My files").count() == 1,
      "at 375 px My files says New folder in words, and the top folder shows no path under its own tab")
check(page.locator(".doc-row").evaluate_all("rs => rs.every(r => r.getBoundingClientRect().right <= 375 && r.querySelector('.lead input'))")
      and page.locator(".docs-bar").bounding_box()["x"] + page.locator(".docs-bar").bounding_box()["width"] <= 375
      and page.locator(".docs-bar").get_by_role("button", name="More", exact=True).is_visible(),
      "at 375 px every row fits with its tick, and the bar fits with what does not fit in More")
check(page.evaluate("""() => { const b = document.querySelector('.docs-bar'), s = b.querySelector('.docs-bar-end .select');
    return !!s && b.getBoundingClientRect().height < 60 && s.getBoundingClientRect().right <= b.getBoundingClientRect().right; }"""),
      "at 375 px the bar is still one row, with Sort by at its end")
page.goto(base + "/trash")
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
page.set_viewport_size({"width": 1280, "height": 720})
bar_action("renamed in the browser", "Restore")
page.locator("dialog[open]").get_by_role("button", name="Restore").click()
page.wait_for_selector("text=The trash is empty", timeout=15000)
page.locator(".doc-tabs").get_by_role("link", name="My files").click()
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "Restore returns it to My files")

# dragging a row onto a folder moves it there; onto the breadcrumb moves it back out
row("renamed in the browser").drag_to(row("Books"))
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('renamed in the browser'))", timeout=15000)
row("Books").get_by_role("link").click()
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "a row dragged onto a folder moves into it")
row("renamed in the browser").drag_to(page.locator(".crumbs").get_by_role("link", name="My files"))
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('renamed in the browser'))", timeout=15000)
page.locator(".crumbs").get_by_role("link", name="My files").click()
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "a row dragged onto the breadcrumb moves back out")

# ticking a row shows the actions without moving the list
before = row("renamed in the browser").bounding_box()["y"]
row("renamed in the browser").locator("input[type=checkbox]").check()
bar = page.locator(".docs-bar")
foot = page.locator(".docs-foot")
foot.get_by_text("1 chosen").wait_for(timeout=5000)
check(row("renamed in the browser").bounding_box()["y"] == before, "the list stays put when a row is ticked")
check(bar.bounding_box()["y"] < before and foot.get_by_role("button", name="Clear").count() == 1 and page.locator(".k-selbar").count() == 0
      and foot.bounding_box()["y"] > page.locator(".docs-list").bounding_box()["y"],
      "the chosen rows' actions sit in one bar above the list; N chosen and Clear are under it")
# one row: the order sits at the bar's right end, and the bar holds no second line
one_row = lambda: page.evaluate("""() => { const b = document.querySelector('.docs-bar'), s = b.querySelector('.docs-bar-end .select');
    const bb = b.getBoundingClientRect(), sb = s && s.getBoundingClientRect();
    return !!sb && bb.height < 60 && sb.right <= bb.right && sb.right > bb.right - 120 && !b.querySelector('.docs-bar-tools'); }""")
check(one_row(), "the bar is one row with Sort by at its right end")
check(page.locator(".doc-row [aria-haspopup=menu]").count() == 0 and "Drop files anywhere" not in page.inner_text("main"),
      "a row has no menu of its own, and My files has no explaining line")
bar_buttons = lambda: page.locator(".docs-bar-acts > .btn, .docs-bar-acts > .menu-wrap > .btn").evaluate_all(
    "bs => bs.map(b => (b.innerText.trim() || b.getAttribute('aria-label')) + (b.disabled ? ' (off)' : ''))")
everything = bar.get_by_role("checkbox", name="Select all", exact=True)
check(everything.bounding_box()["x"] < bar.get_by_role("button", name="New folder").bounding_box()["x"]
      and abs(everything.bounding_box()["y"] - bar.get_by_role("button", name="New folder").bounding_box()["y"]) < 20,
      "Select all comes first on the bar's top line, left of New folder")
drawn = lambda: page.evaluate("""() => [...document.querySelectorAll('.docs-bar input[type=checkbox], .doc-row input[type=checkbox]')]
    .map(c => { const s = getComputedStyle(c); return s.appearance + ' ' + s.borderTopColor + ' ' + s.backgroundColor; })""")
light_ticks = drawn()
check(len(light_ticks) > 2 and all(t.startswith("none") for t in light_ticks), "the tick boxes are the kit's own, not the browser's: %s" % light_ticks[:3])
check(everything.evaluate("c => c.indeterminate"), "Select all shows a dash while only some are chosen")
check(bar_buttons() == ["New folder", "Upload", "Download", "Rename", "Move", "Share", "Archive", "Trash"],
      "the bar holds New folder, Upload, Download, Rename, Move, Share, Archive and Trash, all live for one document: %s" % bar_buttons())
row("Books").locator("input[type=checkbox]").check()
check(bar_buttons() == ["New folder", "Upload", "Download", "Rename (off)", "Move", "Share (off)", "Archive (off)", "Trash"],
      "with a folder chosen too, Rename waits for one, Share and Archive for documents only: %s" % bar_buttons())
row("Books").locator("input[type=checkbox]").uncheck()
page.set_viewport_size({"width": 800, "height": 720})
page.wait_for_function("() => document.querySelector('.docs-bar-acts .menu-wrap')", timeout=5000)
bar.get_by_role("button", name="More", exact=True).click()
check(page.get_by_role("menuitem", name="Trash").count() == 1 and bar.locator(".docs-bar-acts").get_by_role("button", name="New folder").is_visible(),
      "at half-screen the bar keeps its first actions in words and puts the rest in More: %s" % bar_buttons())
check(one_row(), "at half-screen the bar is still one row, with Sort by at its end")
page.keyboard.press("Escape")
page.set_viewport_size({"width": 1280, "height": 720})
page.emulate_media(color_scheme="dark")
dark = page.evaluate("""() => { const [r, g, b] = getComputedStyle(document.querySelector('.docs-bar')).backgroundColor.match(/\\d+/g).map(Number);
    return r + g + b < 300; }""")
dark_ticks = drawn()
page.emulate_media(color_scheme="light")
check(dark, "in the dark look the bar is dark too")
check(all(t.startswith("none") for t in dark_ticks) and dark_ticks != light_ticks, "the tick boxes are drawn for the dark look too: %s" % dark_ticks[:3])
row("Into-open").locator("input[type=checkbox]").focus()
page.keyboard.press("Space")
check(row("Into-open").locator("input[type=checkbox]").is_checked(), "a tick box is ticked from the keyboard")
page.keyboard.press("Space")
shot("selection")
row("Into-open").locator("input[type=checkbox]").check()
got = []
def note_download(d):
    got.append(d.suggested_filename)
page.on("download", note_download)
bar.get_by_role("button", name="Download").click()
page.locator("dialog").get_by_role("button", name="PDF").click()
for _ in range(40):
    if len(got) >= 2:
        break
    page.wait_for_timeout(250)
check(sorted(got) == ["Into-open.pdf", "renamed in the browser.pdf"], "Download saves every ticked document: %s" % got)
row("Into-open").locator("input[type=checkbox]").uncheck()
bar_action("Into-open", "Download")
page.locator("dialog").get_by_role("button", name="reMarkable file").click()
for _ in range(40):
    if len(got) >= 3:
        break
    page.wait_for_timeout(250)
check(got[-1:] == ["Into-open.rmdoc"], "Download for one row asks for the format and saves it: %s" % got)
page.remove_listener("download", note_download)
# press and hold lifts a row: a card with its icon and name follows the pointer, and the row fades
box = row("Into-open").locator(".name-cell span").bounding_box()
page.mouse.move(box["x"] + 5, box["y"] + box["height"] / 2)
page.mouse.down()
page.wait_for_timeout(550)
ghost = page.evaluate("""() => { const g = document.querySelector('.drag-ghost');
    return g && {text: g.innerText, icon: !!g.querySelector('svg')}; }""")
check(bool(ghost) and ghost["icon"] and "Into-open" in ghost["text"], "holding a row lifts it with its icon and name: %s" % ghost)
check("carried" in (row("Into-open").get_attribute("class") or ""), "the lifted row fades in the list")
target = row("Books").bounding_box()
page.mouse.move(target["x"] + 200, target["y"] + target["height"] / 2, steps=8)
check("to Books" in page.locator(".drop-hint").inner_text(), "the hint names the folder under the pointer")
page.keyboard.press("Escape")
page.mouse.up()
page.wait_for_timeout(300)
check(page.locator(".drag-ghost").count() == 0 and page.locator(".drop-hint").count() == 0, "Escape puts the lifted row back")
check("/documents" in page.url and row("Into-open").count() == 1, "Escape moves nothing")
# with a finger: a hold lifts, moving before the hold scrolls instead
def touch(name, to, hold):
    return page.evaluate("""async ([name, to, hold]) => {
        const find = (n) => [...document.querySelectorAll('.doc-row')].find(r => r.innerText.includes(n));
        const from = find(name).querySelector('.name-cell span').getBoundingClientRect();
        const at = {clientX: from.left + 5, clientY: from.top + from.height / 2};
        const ev = (type, where, el) => (el || window).dispatchEvent(new PointerEvent(type, {bubbles: true, cancelable: true,
            pointerId: 7, pointerType: 'touch', isPrimary: true, button: 0, buttons: 1, ...where}));
        ev('pointerdown', at, find(name).querySelector('.name-cell span'));
        if (!hold) ev('pointermove', {clientX: at.clientX, clientY: at.clientY + 30});
        await new Promise((r) => setTimeout(r, 500));
        const lifted = !!document.querySelector('.drag-ghost');
        const dest = find(to).getBoundingClientRect();
        const there = {clientX: dest.left + 200, clientY: dest.top + dest.height / 2};
        ev('pointermove', there);
        ev('pointerup', there);
        return lifted;
    }""", [name, to, hold])
check(touch("Into-open", "Books", False) is False, "moving a finger before the hold scrolls, nothing lifts")
check(row("Into-open").count() == 1, "a scroll moves nothing")
check(touch("Into-open", "Books", True) is True, "holding a finger on a row lifts it")
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('Into-open'))", timeout=15000)
check(True, "a row held and dropped with a finger moves into the folder")
# holding a lifted row over a folder opens it, and the row can be dropped on the breadcrumb from there
row("Books").get_by_role("link").click()
page.wait_for_selector(".doc-row:has-text('Into-open')", timeout=15000)
box = row("Into-open").locator(".name-cell span").bounding_box()
page.mouse.move(box["x"] + 5, box["y"] + box["height"] / 2)
page.mouse.down()
crumb = page.locator(".crumbs").get_by_role("link", name="My files").bounding_box()
page.mouse.move(crumb["x"] + crumb["width"] / 2, crumb["y"] + crumb["height"] / 2, steps=8)
page.mouse.up()
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('Into-open'))", timeout=15000)
check(True, "a row pressed and moved with a mouse lifts at once and drops on the breadcrumb")
page.locator(".crumbs").get_by_role("link", name="My files").click()
page.wait_for_selector(".doc-row:has-text('Into-open')", timeout=15000)
check(row("Books").get_by_role("link").count() == 1 and "/documents" in page.url, "a short press is still a click: the list is shown")
box = row("Into-open").locator(".name-cell span").bounding_box()
page.mouse.move(box["x"] + 5, box["y"] + box["height"] / 2)
page.mouse.down()
target = row("Books").bounding_box()
page.mouse.move(target["x"] + 200, target["y"] + target["height"] / 2, steps=8)
page.wait_for_timeout(1300)
opened = page.url
page.keyboard.press("Escape")
page.mouse.up()
check(opened.rstrip("/").split("/")[-1] != "documents", "holding a lifted row over a folder opens it: %s" % opened)
page.locator(".crumbs").get_by_role("link", name="My files").click()
page.wait_for_selector(".doc-row:has-text('Into-open')", timeout=15000)
check(page.evaluate("() => document.querySelector('.doc-row a.name-cell').draggable") is False, "the link inside a row is not dragged by the browser")
check(page.evaluate("() => getComputedStyle(document.querySelector('.doc-row')).userSelect") == "none", "rows are moved, their text is not selected")
row("renamed in the browser").locator("input[type=checkbox]").check()
page.locator(".docs-bar").get_by_role("button", name="Archive").click()
shot("confirm")
check("It leaves the tablet at its next sync." in page.locator("dialog[open]").inner_text(), "Archive asks first and says what the tablet will do")
page.locator("dialog").get_by_role("button", name="Archive").click()
page.locator(".docs-act .k-result", has_text="Archived").wait_for(timeout=15000)
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('renamed in the browser'))", timeout=15000)
check(True, "archive removes it from the list")
page.locator(".doc-tabs").get_by_role("link", name="Archive").click()
page.wait_for_selector(".k-row:has-text('renamed in the browser')", timeout=15000)
shot("archive")
archived = page.locator(".k-row", has_text="renamed in the browser")
acts = page.locator(".docs-bar-acts > .btn").evaluate_all("bs => bs.map(b => (b.innerText.trim() || b.getAttribute('aria-label')) + (b.disabled ? ' (off)' : ''))")
check(archived.locator(".ri.thumb.paper").count() == 1 and acts == ["Restore (off)", "Trash (off)"]
      and "Documents kept on this server" not in page.inner_text("main"),
      "an archived document is a row with its tile; Restore and Trash wait in the bar, and no line explains: %s" % acts)
# Trash moves an archived document into the trash, in one request
page.evaluate("""async () => { const fd = new FormData(); fd.append('parent', 'root');
    fd.append('file', new File(['%PDF-1.4 spare'], 'Archived spare.pdf', {type: 'application/pdf'}));
    await fetch('/ui/api/documents/upload', {method: 'POST', body: fd}); }""")
spare = [e["id"] for e in page.request.get(base + "/ui/api/documents").json()["Entries"] if e["name"] == "Archived spare"][0]
page.evaluate("id => fetch('/ui/api/documents/' + id + '/archive', {method: 'POST', headers: {'Content-Type': 'application/json'}})", spare)
asked_api = []
def note_archive_call(r):
    if "/ui/api/archive/" in r.url:
        asked_api.append((r.method, r.url.split("/ui/api/")[-1]))
page.on("request", note_archive_call)
page.reload()
page.locator(".k-row", has_text="Archived spare").locator("input[type=checkbox]").check()
page.locator(".docs-bar").get_by_role("button", name="Trash").click()
page.wait_for_function("() => ![...document.querySelectorAll('.k-row')].some(r => r.innerText.includes('Archived spare'))", timeout=15000)
check(asked_api == [("POST", "archive/%s/trash" % spare)], "Trash asks the server once to move it: %s" % asked_api)
page.remove_listener("request", note_archive_call)
trash_names = [e["name"] for e in page.request.get(base + "/ui/api/documents").json()["Trash"]]
check("Archived spare" in trash_names, "an archived document moved to Trash waits in the trash: %s" % trash_names)
archived = page.locator(".k-row", has_text="renamed in the browser")
archived.locator("input[type=checkbox]").check()
page.locator(".docs-bar").get_by_role("button", name="Restore").click()
page.wait_for_selector("text=Nothing is archived", timeout=15000)
check(True, "archive page lists it and restores it")
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "the restored document is back in the list")

# a change made elsewhere shows up without reloading the page
page.evaluate("""async () => {
    const fd = new FormData();
    fd.append('parent', 'root');
    fd.append('file', new File(['%PDF-1.4 live'], 'pushed-live.pdf', {type: 'application/pdf'}));
    await fetch('/ui/api/documents/upload', {method: 'POST', body: fd});
}""")
page.wait_for_selector(".doc-row:has-text('pushed-live')", timeout=15000)
check(True, "the list updates live when something changes on the server")

# delete forever from the trash, one item and then all that is left
bar_action("pushed-live", "Trash")
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('pushed-live'))", timeout=15000)
bar_action("Into-open", "Trash")
page.goto(base + "/trash")
bar_action("pushed-live", "Delete forever")
delete_forever()
page.wait_for_function("() => ![...document.querySelectorAll('.doc-row')].some(r => r.innerText.includes('pushed-live'))", timeout=15000)
check(page.locator(".doc-row", has_text="Into-open").count() == 1, "Delete forever removes one item from the trash")
# a folder in the trash with a folder in it: emptying the trash takes both, nothing stays behind
shelf = page.request.post(base + "/ui/api/folders", data={"name": "Old shelf", "parentId": "trash"}).json()
page.request.post(base + "/ui/api/folders", data={"name": "Inner shelf", "parentId": shelf["ID"]})
page.reload()
page.wait_for_selector(".doc-row:has-text('Old shelf')", timeout=15000)
page.locator(".docs-bar").get_by_role("checkbox", name="Select all", exact=True).check()
page.locator(".docs-bar").get_by_role("button", name="Delete forever").click()
asked = page.locator("dialog").inner_text()
check('"Old shelf"' in asked and '"Into-open"' in asked and "A folder goes with what is in it." in asked, "Delete forever names what goes: %r" % asked)
# something trashed on the tablet while the question is open was not named, so it stays
page.request.post(base + "/ui/api/folders", data={"name": "Late arrival", "parentId": "trash"}).json()
delete_forever()
# the chosen go one by one, and the live list drops each as it goes: wait for the last, not the first
page.wait_for_function("() => { const rs = [...document.querySelectorAll('.doc-row')]; return rs.length === 1 && rs[0].innerText.includes('Late arrival'); }", timeout=30000)
left = [e["name"] for e in page.request.get(base + "/ui/api/documents").json()["Trash"]]
check(left == ["Late arrival"], "an item that reaches the trash after the list loaded survives Delete forever: %s" % left)
bar_action("Late arrival", "Delete forever")
delete_forever()
page.wait_for_selector("text=The trash is empty", timeout=15000)
check(page.get_by_role("button", name="Empty trash").count() == 0, "Select all and Delete forever empty the trash, which has no Empty trash")
listing = json.dumps(page.request.get(base + "/ui/api/documents").json())
check("Inner shelf" not in listing and "Old shelf" not in listing, "a folder in the trash goes with what is in it")

page.goto(base + "/activity")
page.wait_for_selector("text=Archived \"renamed in the browser\"", timeout=15000)
check(True, "activity page shows the history")
shot("activity")
page.get_by_role("button", name="Sent emails").click()
failed = page.locator("details.k-fold").filter(has_text="Not sent").first
failed.wait_for(timeout=15000)
check(not page.get_by_text("email is not set up on this server").is_visible(), "a refused email says Not sent, with the mail server's words folded away")
failed.locator("summary").click()
page.get_by_text("email is not set up on this server").wait_for(timeout=5000)
check(True, "sent emails show an email refused without email set up, with the reason under it")
# a long history kept the documents bar only as a sliver (main's column squeezed it); now it keeps its height and stays
# at the top while the list scrolls under it
page.route("**/ui/api/events", lambda r: r.fulfill(status=200, content_type="application/json",
           body=json.dumps([{"id": i, "kind": "doc.uploaded", "at": "2026-12-19T05:00:00Z", "data": {"name": "Long list %d" % i}} for i in range(60)])))
page.set_viewport_size({"width": 1100, "height": 600})
page.goto(base + "/activity")
page.wait_for_selector(".k-row:has-text('Long list 59')", timeout=15000)
bar = "() => { const r = document.querySelector('.doc-tabs').getBoundingClientRect(); return [Math.round(r.height), Math.round(r.top - document.querySelector('main').getBoundingClientRect().top)] }"
before = page.evaluate(bar)
page.evaluate("() => document.querySelector('main').scrollTo(0, 2000)")
page.wait_for_timeout(300)
after = page.evaluate(bar)
check(before[0] >= 40 and after == before and page.locator(".doc-tabs").get_by_role("link", name="My files").is_visible(),
      "on a long history the documents bar keeps its height and stays at the top: %s then %s" % (before, after))
page.unroute("**/ui/api/events")
page.set_viewport_size({"width": 1280, "height": 720})

import re

# a row shows the tablet's picture of the document's first page in its tile, at the tile's size; a row without one,
# or whose picture fails, keeps the plain tile
import struct, zlib
def png(w, h, shade):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
    rows = b"".join(b"\0" + bytes([shade]) * w for _ in range(h))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 0, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
pic = "5e5e5e5e-0000-4000-8000-00000000e2f1"
buf = io.BytesIO()
with zipfile.ZipFile(buf, "w") as z:
    z.writestr(pic + ".metadata", '{"visibleName": "With a first page", "type": "DocumentType", "parent": ""}')
    z.writestr(pic + ".content", '{"fileType": "notebook", "formatVersion": 2, "cPages": {"pages": [{"id": "p1", "idx": {"value": "ba"}}, {"id": "p2", "idx": {"value": "bb"}}]}}')
    z.writestr(pic + ".thumbnails/p1.png", png(234, 312, 40))
    z.writestr(pic + ".thumbnails/p2.png", png(234, 312, 220))
page.request.post(base + "/ui/api/documents/upload", headers=OWN_PAGE, multipart={"parent": "root", "file": {"name": "With a first page.rmdoc", "mimeType": "application/zip", "buffer": buf.getvalue()}})
# a sync 1.5 tablet uploads no pictures: a notebook's first page is drawn by the server, and a PDF without a stored
# picture is not asked for
with open(os.path.join(os.path.dirname(__file__), "..", "fixtures", "rm6", "writing_tools.rm"), "rb") as f:
    ink = f.read()
for doc_id, name, file_kind in (("5e5e5e5e-0000-4000-8000-00000000e2f2", "Drawn on the server", "notebook"), ("5e5e5e5e-0000-4000-8000-00000000e2f3", "A PDF with no picture", "pdf")):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr(doc_id + ".metadata", '{"visibleName": "%s", "type": "DocumentType", "parent": ""}' % name)
        z.writestr(doc_id + ".content", '{"fileType": "%s", "formatVersion": 2, "cPages": {"pages": [{"id": "p1", "idx": {"value": "ba"}}]}}' % file_kind)
        z.writestr(doc_id + "/p1.rm", ink)
    page.request.post(base + "/ui/api/documents/upload", headers=OWN_PAGE, multipart={"parent": "root", "file": {"name": name + ".rmdoc", "mimeType": "application/zip", "buffer": buf.getvalue()}})
thumbs_asked = []
def note_thumbnail(r):
    if "/thumbnail" in r.url:
        thumbs_asked.append(r.url)
page.on("request", note_thumbnail)
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('With a first page') .k-pic.on", timeout=15000)
tile = lambda name: page.locator(".doc-row", has_text=name).first.locator(".ri.thumb").bounding_box()
picture = page.locator(".doc-row", has_text="With a first page").first.locator(".k-pic").bounding_box()
check(tile("With a first page") == picture and round(picture["width"]) == 36 and round(picture["height"]) == 44,
      "the first page's picture fills the paper tile at its size: %s in %s" % (picture, tile("With a first page")))
shade = page.evaluate("""() => { const i = [...document.querySelectorAll('.doc-row')].find(r => r.textContent.includes('With a first page')).querySelector('.k-pic');
  const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight; const g = c.getContext('2d'); g.drawImage(i, 0, 0); return g.getImageData(5, 5, 1, 1).data[0] }""")
check(shade == 40, "the picture is of the first page by its place, not by its file name: %s" % shade)
page.wait_for_selector(".doc-row:has-text('Drawn on the server') .k-pic.on", timeout=15000)
drawn = page.request.get(base + "/ui/api/documents/5e5e5e5e-0000-4000-8000-00000000e2f2/thumbnail")
check(drawn.ok and drawn.headers["content-type"] == "image/svg+xml" and "<path" in drawn.text(),
      "a notebook without a stored picture shows its first page drawn by the server")
page.wait_for_timeout(1000)
check(page.locator(".doc-row", has_text="A PDF with no picture").first.locator(".k-pic").count() == 0 and not any("00000000e2f3" in u for u in thumbs_asked),
      "a PDF without a stored picture or a file of its own is not asked for a picture and keeps its tile: %s" % thumbs_asked)
page.remove_listener("request", note_thumbnail)
page.route("**/thumbnail*", lambda r: r.fulfill(status=404, body=""))
page.reload()
page.wait_for_selector(".doc-row:has-text('With a first page')", timeout=15000)
page.wait_for_timeout(500)
check(page.locator(".doc-row", has_text="With a first page").first.locator(".k-pic").count() == 0 and tile("With a first page")["height"] == 44,
      "a picture that fails leaves the plain tile")
page.unroute("**/thumbnail*")
for doc_id in (pic, "5e5e5e5e-0000-4000-8000-00000000e2f2", "5e5e5e5e-0000-4000-8000-00000000e2f3"):
    page.request.patch(base + "/ui/api/documents/" + doc_id + "/parent", headers=OWN_PAGE, data={"parent": "trash"})

# a PDF's first page is drawn in the browser from its own file, fetched in byte ranges; the picture is kept, so the
# next visit fetches nothing
def tiny_pdf(text):
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
            None, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    draw = b"0 0 0 rg 0 0 612 792 re f BT /F1 48 Tf 1 1 1 rg 72 700 Td (" + text + b") Tj ET"
    objs[3] = b"<< /Length %d >>\nstream\n" % len(draw) + draw + b"\nendstream"
    out, offs = bytearray(b"%PDF-1.4\n"), []
    for i, o in enumerate(objs, 1):
        offs.append(len(out)); out += b"%d 0 obj\n" % i + o + b"\nendobj\n"
    x = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % o for o in offs)
    return bytes(out + b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % x)
up = page.request.post(base + "/ui/api/documents/upload", headers=OWN_PAGE, multipart={"parent": "root", "file": {"name": "Page one drawn.pdf", "mimeType": "application/pdf", "buffer": tiny_pdf(b"One")}})
drawn_pdf = up.json()[0]["ID"]
files = []
def note_pdf_file(r):
    if r.url.endswith("/file"):
        files.append(r.url)
page.on("request", note_pdf_file)
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('Page one drawn') .k-pic.on", timeout=20000)
dark = page.evaluate("""() => { const i = [...document.querySelectorAll('.doc-row')].find(r => r.textContent.includes('Page one drawn')).querySelector('.k-pic');
  const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight; const g = c.getContext('2d'); g.drawImage(i, 0, 0); return g.getImageData(2, c.height - 3, 1, 1).data[0] }""")
check(dark < 60 and any(drawn_pdf in u for u in files), "a PDF's row shows its first page, drawn in the browser from its own file: %s %s" % (dark, files[-1:]))
whole = page.request.get(base + "/ui/api/documents/" + drawn_pdf + "/file", headers={"Range": "bytes=0-7"})
check(whole.status == 206 and whole.body() == b"%PDF-1.4" and "sandbox" in whole.headers.get("content-security-policy", ""),
      "the PDF's own file comes in the byte ranges asked for, as a download that runs nothing")
files.clear()
page.reload()
page.wait_for_selector(".doc-row:has-text('Page one drawn') .k-pic.on", timeout=20000)
check(not [u for u in files if drawn_pdf in u], "a drawn PDF page is kept: the next visit fetches nothing: %s" % files)
page.remove_listener("request", note_pdf_file)
page.request.patch(base + "/ui/api/documents/" + drawn_pdf + "/parent", headers=OWN_PAGE, data={"parent": "trash"})
