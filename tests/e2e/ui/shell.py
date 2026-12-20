# The component set, the dark theme on a phone, the static files and renaming the own account.
# Run by ui.py in one namespace with the other areas, in its order: what an area before this one set up is here.

# the component set, and the action pattern: ask with what the tablet will do, progress in place, a result that
# stays; a failure toast stays until it is closed
# pdf.js, the largest part of the web ui, loads only when a document is opened in the reader or a PDF row is drawn: a
# fresh context, signed in as this one, so nothing comes from the cache, on a list with no PDF in it
fresh = page.context.browser.new_context(storage_state=page.context.storage_state())
cold = fresh.new_page()
fetched = []
cold.on("request", lambda r: fetched.append(r.url.rsplit("/", 1)[-1]) if "/assets/" in r.url else None)
cold.route("**/ui/api/documents", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"Entries": [
    {"id": "5e5e5e5e-0000-4000-8000-0000000c01d1", "name": "A notebook", "type": "notebook", "lastModified": "2026-12-19T05:00:00Z", "size": 10}], "Trash": []}))
           if r.request.method == "GET" else r.continue_())
cold.goto(base + "/documents")
cold.wait_for_selector(".doc-row:has-text('A notebook')", timeout=15000)
cold.wait_for_timeout(500)
check(any(u.endswith(".js") for u in fetched) and not [u for u in fetched if u.startswith("pdf")], "My files without a PDF loads without pdf.js: %s" % fetched)
fresh.close()
page.goto(base + "/design")
page.wait_for_selector("h1:has-text('Components')", timeout=15000)
check(page.locator(".k-tile").count() == 4, "the component page shows the four tiles")
thumbs = page.evaluate("() => [...document.querySelectorAll('[data-thumbs] .ri.thumb')].map((e) => [e.classList.contains('paper') ? 'paper' : 'folder', Math.round(e.getBoundingClientRect().width), Math.round(e.getBoundingClientRect().height)])")
check(thumbs == [["folder", 36, 36], ["paper", 36, 44]], "a document's row has its tile: a folder 36 square, a page 36 by 44: %s" % thumbs)
# groups that open each on its own: the one that needs you is open, a press opens another and leaves it open, a second
# press closes that one; a closed group's state stays on its one line; the projects' own icons stand in a row's tile
folds = page.locator("[data-folds]")
expanded = lambda: [h.get_attribute("aria-expanded") for h in folds.locator(".k-foldg-head").all()]
check(expanded() == ["false", "true", "false"] and folds.locator(".k-foldg.open .k-foldg-head .k-status").inner_text() == "Needs you",
      "the group that needs you opens by itself and says so: %s" % expanded())
folds.locator(".k-foldg-head", has_text="Link to this server").click()
check(expanded() == ["true", "true", "false"] and folds.get_by_text("Sync now").is_visible(),
      "opening a group leaves the open one open, so a second look costs no press: %s" % expanded())
folds.locator(".k-foldg-head", has_text="Link to this server").click()
check(expanded() == ["false", "true", "false"], "a second press closes it, and only it: %s" % expanded())
st = page.evaluate("""() => { const g = document.querySelector('[data-folds] .k-foldg.open');
  const inner = (el) => Math.round(el.getBoundingClientRect().right - parseFloat(getComputedStyle(el).paddingRight));
  return [inner(g.querySelector(':scope > .k-foldg-head')), ...new Set([...g.querySelectorAll(':scope > .k-foldg-rows > .k-row')].map((r) => Math.round((r.querySelector(':scope > .m') || r.querySelector(':scope > .x')).getBoundingClientRect().right)))]; }""")
check(len(st) == 2 and st[0] == st[1] and folds.locator("svg[data-brand=rmobsidian]").count() == 1, "a group's rows end flush at the row's right edge, under the head's arrow: %s" % st)
# a run goes on in a closed group, and its head says so: Working, then Done until the group is opened again
off_group = folds.locator(".k-foldg", has=page.locator(".k-foldg-head", has_text="When something is off"))
off_head = folds.locator(".k-foldg-head", has_text="When something is off")
if off_head.get_attribute("aria-expanded") != "true":
    off_head.click()
off_group.get_by_role("button", name="Restart").click()
page.locator("dialog[open]").get_by_role("button", name="Restart").click()
off_group.locator(".k-progress").wait_for(timeout=5000)
off_head.click()
check(off_head.locator(".k-status").inner_text() == "Working", "a closed group with a run inside says Working: %s" % off_head.inner_text())
page.wait_for_function("() => [...document.querySelectorAll('[data-folds] .k-foldg-head')].some((h) => h.innerText.includes('When something is off') && h.innerText.includes('Done'))", timeout=6000)
off_head.click()
check(off_group.locator(".k-result", has_text="Restarted the demo").count() == 1, "opening it shows the run's result")
off_head.click()
check(off_head.locator(".k-status").count() == 0, "once seen, the result leaves the closed head")
# on a phone the shell's own rules stay on the shell: no class of the page around it reaches inside a kit row
page.set_viewport_size({"width": 375, "height": 812})
leaks = page.evaluate("""() => [...document.querySelectorAll('.k-row .main, .k-result .main, .k-notice .main')].map((e) => getComputedStyle(e))
    .filter((c) => c.paddingBottom !== '0px' || c.overflowY !== 'visible').length""")
check(leaks == 0 and page.locator(".k-row .main").count() > 0, "at 375 px no shell rule reaches inside the kit's rows: %d leak" % leaks)
# (a row with a state or a chevron keeps them on its first line, at the right edge, as in the prototype)
narrow = page.evaluate("() => [...document.querySelectorAll('.k-row:not(.keep):not(:has(> .m)):not(:has(> .k-chev)) > .main')].filter((e) => e.offsetParent && e.getBoundingClientRect().width < 200).length")
check(narrow == 0, "at 375 px a row's text keeps the row's width, and its value or buttons go below it: %d squeezed" % narrow)
page.set_viewport_size({"width": 1280, "height": 800})
# the timeline: a label per day, then each event's time, its dot on the rail and what happened with why
tl = page.locator("[data-timeline]")
check(tl.locator("li.day").all_inner_texts() == ["TODAY", "YESTERDAY"] or [t.lower() for t in tl.locator("li.day").all_inner_texts()] == ["today", "yesterday"],
      "the timeline labels each day once")
check(tl.locator("li.ev").count() == 4 and tl.locator("li.ev .rail .k-dot.bad").count() == 1 and "Because Bookmarks was updated." in tl.inner_text(),
      "each event has its time, its dot and why")
# a field: its label names the input, its help is read with it, and an error takes the help's place in red
fields = page.locator("[data-fields]")
check(fields.get_by_label("Address").input_value() == "couchdb" and fields.get_by_label("Address").get_attribute("aria-describedby") is not None, "a field's label names its input and its help is read with it")
fields.get_by_label("Address").fill("")
check(fields.locator(".k-field.error [role=alert]").inner_text() == "Fill in the address first." and fields.get_by_label("Password").get_attribute("aria-invalid") == "true", "an error replaces the help and marks the input")
fields.get_by_label("Address").fill("couchdb")
check(page.locator(".k-kinds .k-kind").count() == 3 and page.locator(".k-setup-steps > li").count() == 3, "the kinds to add and the numbered setup steps show")
# a list with its preview: the pane shows the chosen item's facts and plan; the selection bar shows only while
# something is chosen, and Clear empties it
split = page.locator("[data-split]")
check(split.locator(".k-pane").count() == 0 and split.locator(".k-selbar").count() == 0, "a list with nothing chosen has no pane and no selection bar")
split.get_by_role("button", name="Preview").first.click()
check(split.locator(".k-pane .k-facts dt").first.inner_text() == "Version" and split.locator(".k-pane .k-plan li").count() == 3, "the pane shows the item's facts and its plan")
split.get_by_role("checkbox", name="Choose Bookmarks").check()
split.get_by_role("checkbox", name="Choose Calendar pages").check()
check(split.locator(".k-selbar b").inner_text() == "2 chosen", "the selection bar counts what is chosen")
page.emulate_media(color_scheme="dark")
check(page.evaluate("""() => { const [r, g, b] = getComputedStyle(document.querySelector('.k-selbar')).backgroundColor.match(/\\d+/g).map(Number);
    return r + g + b < 300; }"""), "in the dark look the selection bar is dark too")
page.emulate_media(color_scheme="light")
lead_first = split.locator(".k-row").first.evaluate("(r) => r.firstElementChild.className === 'lead' && !!r.firstElementChild.querySelector('.k-check')")
check(lead_first, "a row to choose from has its check box first, before the name")
split.locator(".k-selbar").get_by_role("button", name="Clear").click()
check(split.locator(".k-selbar").count() == 0 and split.get_by_role("checkbox", name="Choose Bookmarks").is_checked() is False, "Clear empties the choice and the bar goes")
page.locator("[data-action]").get_by_role("button", name="Back up now").click()
check(page.locator("dialog .k-what").first.inner_text().startswith("No restart"), "an action asks first and says what the tablet will do")
page.locator("dialog").get_by_role("button", name="Back up", exact=True).click()
page.locator("[data-action] .k-result").filter(has_text="Backed up").wait_for(timeout=10000)
check(True, "the action shows its progress in place and a result line that stays")
page.get_by_role("switch", name="Pretend the tablet is away").check()
page.locator("[data-action]").get_by_role("button", name="Back up now").click()
page.locator("dialog").get_by_role("button", name="Run when it is back").click()
page.locator("[data-action] .k-result").filter(has_text="Queued").wait_for(timeout=10000)
check(True, "an action the tablet can not run now is queued instead of refused")
page.locator("[data-danger]").get_by_role("button", name="Unpair the demo").click()
page.locator("dialog[open]").wait_for(timeout=5000)
check(page.evaluate("() => document.activeElement.textContent") == "Cancel", "a dangerous action's dialog opens with Cancel focused")
page.keyboard.press("Enter")
page.locator("dialog[open]").wait_for(state="detached", timeout=5000)
check(page.locator("[data-danger] .k-result").count() == 0, "Enter on a dangerous action's dialog just opened runs nothing")
# Run when it can: an action that waits on a tablet reads its readiness; asleep, its dialog says why and its button
# queues it on the server with its own args, confirmed by name; the result says when it runs, and Cancel takes it off
wait_asks = []
def answer_ready(r):
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"reachable": False, "lastSeen": None, "battery": None,
        "restarts": {"count": 0, "windowMin": 10, "nextOkAt": None}, "busy": None, "goodTime": False, "reason": "Not now: the tablet is asleep or off the network. Wake it, then try again."}))
def answer_queue(r):
    wait_asks.append((r.request.method, r.request.url.split("/ui/api/")[1], r.request.post_data))
    r.fulfill(status=200, content_type="application/json", body='{"id": 7, "runAt": null}' if r.request.method == "POST" else '{"cancelled": true, "running": false}')
page.route("**/ui/api/tablets/demo/readiness", answer_ready)
page.route("**/ui/api/tablets/demo/queue**", answer_queue)
page.locator("[data-wait-on]").get_by_role("button", name="Show the action that waits on a tablet").click()
page.wait_for_timeout(500)
page.locator("[data-wait-on]").get_by_role("button", name="Restart the demo").click()
asleep = page.locator("dialog[open]")
asleep.get_by_role("button", name="Run when it is back").wait_for(timeout=10000)
check("asleep or away" in asleep.inner_text() and asleep.get_by_role("button", name="Restart", exact=True).count() == 0, "an asleep tablet's dialog says why and offers to run it when it is back")
asleep.get_by_role("button", name="Run when it is back").click()
page.locator("[data-wait-on]").get_by_text("Queued: runs when it is back").wait_for(timeout=10000)
check(wait_asks[:1] and wait_asks[0][0] == "POST" and wait_asks[0][1] == "tablets/demo/queue"
      and json.loads(wait_asks[0][2]) == {"action": "restart", "args": {"confirmed": "restart"}, "when": "back"},
      "the queue gets the action, its args confirmed by name, and when: %s" % wait_asks)
page.locator("[data-wait-on]").get_by_role("button", name="Cancel").click()
page.locator("[data-wait-on]").get_by_role("button", name="Restart the demo").wait_for(timeout=10000)
check(("DELETE", "tablets/demo/queue/7", None) in wait_asks, "Cancel takes the waiting action off the server: %s" % wait_asks)
# the stubs stay: the demo reads its tablet every 30 seconds while it is on the page
# an action the tablet can not run now and that has no queue: the dialog says why and offers Close only
page.locator("[data-waits]").get_by_role("button", name="Sync the demo").click()
waits = page.locator("dialog[open]")
check("away" in waits.locator(".k-what").inner_text() and [b.strip() for b in waits.get_by_role("button").all_inner_texts()] == ["Close"],
      "a blocked action with no queue says why and offers Close only: %s" % waits.get_by_role("button").all_inner_texts())
waits.get_by_role("button", name="Close").click()
# a required tick: the dialog's main button waits for it, and it starts unticked each time the dialog opens
req = page.locator("[data-requires]")
req.get_by_role("button", name="Put back the demo").click()
dialog = page.locator("dialog[open]")
tick = dialog.get_by_role("checkbox", name="I know the documents on the tablet are replaced")
check(not tick.is_checked() and dialog.get_by_role("button", name="Put back", exact=True).is_disabled(), "a required tick starts unticked and the main button waits for it")
page.keyboard.press("Enter")
check(req.locator(".k-result").count() == 0 and dialog.count() == 1, "Enter without the tick runs nothing")
tick.check()
check(dialog.get_by_role("button", name="Put back", exact=True).is_enabled(), "the tick enables the main button")
dialog.get_by_role("button", name="Cancel").click()
req.get_by_role("button", name="Put back the demo").click()
check(not page.locator("dialog[open]").get_by_role("checkbox").is_checked(), "the tick is given again every time the dialog opens")
page.locator("dialog[open]").get_by_role("checkbox").check()
page.locator("dialog[open]").get_by_role("button", name="Put back", exact=True).click()
req.locator(".k-result").filter(has_text="Put back the demo").wait_for(timeout=10000)
check(True, "with the tick the action runs")
page.get_by_role("button", name="Show a failure").click()
page.wait_for_timeout(4000)
check(page.locator(".toast.error").count() == 1, "a failure toast stays")
failure_toast = page.locator(".toast.error")
check("SSH" not in failure_toast.locator("span").first.evaluate("(e) => e.firstChild.textContent") and failure_toast.locator("details.k-details summary").inner_text() == "Details"
      and not failure_toast.locator("pre").is_visible(), "a failure toast is one plain sentence, the raw text folded under Details")
page.locator(".toast.error").get_by_role("button", name="Close").click()
check(page.locator(".toast.error").count() == 0, "a failure toast closes")

# dark theme and a phone-sized window
page.goto(base + "/settings")
page.get_by_role("button", name="Look").click()
page.get_by_role("option", name="Dark").click()
check(page.evaluate("() => document.documentElement.dataset.theme") == "dark", "Look in Settings switches to dark")
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
shot("documents-dark")
page.set_viewport_size({"width": 390, "height": 780})
page.wait_for_timeout(300)
check(page.evaluate("() => document.documentElement.scrollWidth <= window.innerWidth"), "the page fits a phone screen without sideways scrolling")
shot("documents-phone")
check(page.locator(".bottom-places").is_visible() and page.locator(".bottom-places a").all_inner_texts() == ["Tablet", "Documents", "Connections", "Settings"] and not page.locator(".places").is_visible(),
      "on a phone the four places move to a bar at the bottom")
page.locator(".bottom-places").get_by_role("link", name="Settings").click()
page.wait_for_url("**/settings", timeout=5000)
check(page.locator(".bottom-places a.on").inner_text() == "Settings", "the bottom bar opens a place and marks it")
shot("menu-phone")
page.set_viewport_size({"width": 1280, "height": 720})

page.goto(base + "/some/deep/link")
page.wait_for_timeout(500)
check(page.evaluate("() => !!document.querySelector('#root')"), "deep links are served the app")

# the static files come with the right types; pdf.js's worker is bundled under /assets/ (checked with the reader)
for path, ctype in (("/favicon.ico", "image/"), ("/robots.txt", "text/plain")):
    r = page.request.get(base + path)
    check(r.status == 200 and ctype in r.headers.get("content-type", ""), "%s is served as %s" % (path, ctype))

# renaming your own account: signed out, the new name signs in, the paired device followed
page.goto(base + "/settings/users")
page.wait_for_selector("tr:has-text('test')", timeout=15000)
row_action("test", "Edit")
page.locator("dialog input[name=userid]").fill("owner")
page.locator("dialog").get_by_role("button", name="Save changes").click()
page.locator("dialog").get_by_role("button", name="Rename and sign out").click()
# the dialog has a password field too: wait for the sign-in form itself
page.wait_for_selector(".login form", timeout=15000)
check(True, "renaming your own account signs you out")
page.locator("input").first.fill("test")
page.locator("input[type=password]").fill("testpass")
page.locator("button[type=submit]").click()
page.wait_for_selector("[role=alert]", timeout=15000)
page.locator("input").first.fill("owner")
page.locator("input[type=password]").fill("testpass")
page.locator("button[type=submit]").click()
page.wait_for_selector("tr:has-text('owner')", timeout=15000)
page.goto(base + "/documents")
page.wait_for_selector(".doc-row:has-text('renamed in the browser')", timeout=15000)
check(True, "the new name signs in and the documents are there; the old name does not")
page.goto(base + "/devices")
page.locator(".device-row").first.wait_for(timeout=15000)
check(page.locator(".device-row", has_text="Work laptop").count() == 1, "paired devices follow the renamed account")
# Search: Ctrl K opens it; the server's answer and the pages are listed, and only a path of this site is kept;
# the arrows move and Enter opens; Escape closes
finds = []
def answer_find(r):
    finds.append(r.request.url)
    r.fulfill(status=200, content_type="application/json", body=json.dumps([
        {"kind": "document", "title": "Account notes", "sub": "My files", "href": "/documents/CHANGE_ME"},
        {"kind": "document", "title": "Account elsewhere", "sub": "", "href": "//example.com/documents"},
        {"kind": "connection", "title": "Account link", "sub": "", "href": "https://example.com/"},
    ]))
page.route("**/ui/api/find?*", answer_find)
page.goto(base + "/tablet")
# Ctrl K is heard once the shell is drawn and its effects have run, which is after the page's load event on a slow
# machine. The server's green dot is drawn from the version's own answer, in a later render than the shell, so once
# it shows Search is listening
page.locator(".rail .server-dot.up").wait_for(timeout=15000)
page.keyboard.press("Control+k")
finder = page.locator("dialog.find-box[open]")
finder.wait_for(timeout=10000)
finder.get_by_role("combobox").fill("account")
finder.get_by_role("option", name="Account notes").wait_for(timeout=10000)
titles = [t.split("\n")[0] for t in finder.get_by_role("option").all_inner_texts()]
check(titles[:1] == ["Account notes"] and "Account elsewhere" not in titles and "Account link" not in titles and "Your account" in titles
      and any("q=account" in u for u in finds),
      "Search lists the server's answer and the pages, and drops an address of another site: %s" % titles)
finder.get_by_role("combobox").press("ArrowDown")
check(finder.locator("li.on").inner_text().startswith(titles[1]), "the arrows move the choice")
for _ in range(titles.index("Your account") - 1):
    finder.get_by_role("combobox").press("ArrowDown")
finder.get_by_role("combobox").press("Enter")
page.wait_for_url("**/settings/account", timeout=10000)
check(page.locator("dialog.find-box[open]").count() == 0, "Enter opens the choice and closes the box")
page.keyboard.press("Control+k")
finder.wait_for(timeout=10000)
page.keyboard.press("Escape")
check(page.locator("dialog.find-box[open]").count() == 0, "Escape closes Search")
page.unroute("**/ui/api/find?*")
# every fixed entry of Search opens the page that holds it today: picked from the box, it lands on that page and shows
# the thing, so a page that moves without its entry fails here. [title, where, the path it lands on, what shows there]
page.route("**/ui/api/find?*", lambda r: r.fulfill(status=200, content_type="application/json", body="[]"))
heading = lambda name: lambda: page.get_by_role("heading", name=name, exact=True).first.is_visible()
doc_tab = lambda name: lambda: page.locator(".doc-tabs a.on").inner_text().strip() == name
in_view = lambda sel: lambda: page.locator(sel).evaluate("(e) => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.top < innerHeight; }")
fixed = [
    ("Tablet", "Page", r"/tablet/[^/]+", lambda: page.locator(".tablet-tabs").is_visible()),
    ("Documents", "Page", r"/documents", doc_tab("My files")),
    ("Trash", "Documents", r"/trash", doc_tab("Trash")),
    ("Archive", "Documents", r"/archive", doc_tab("Archive")),
    ("Activity", "Documents", r"/activity", doc_tab("Activity")),
    ("Connections", "Page", r"/connections", heading("Connections")),
    ("Screen share", "Tablet", r"/screenshare", lambda: page.get_by_role("heading", name="There is nothing at this address").count() == 0),
    ("Mods", "Tablet", r"/tablet/[^/]+/mods(/.*)?", lambda: page.get_by_role("heading", name="There is nothing at this address").count() == 0),
    ("Settings", "Page", r"/settings", heading("Settings")),
    ("Devices and apps", "Settings", r"/settings/devices", heading("Devices and apps")),
    ("Add a tablet", "Settings · Devices and apps", r"/settings/devices", heading("Devices and apps")),
    ("Log", "Tablet · Overview", r"/tablet/[^/]+", in_view("#log")),
    ("Backups", "Tablet", r"/tablet/[^/]+/backups", lambda: page.locator(".tablet-tabs").is_visible()),
    ("reMarkable OS", "Tablet", r"/tablet/[^/]+/os", lambda: page.locator(".tablet-tabs").is_visible()),
    ("Tools", "Tablet", r"/tablet/[^/]+/tools", lambda: page.locator(".tablet-tabs").is_visible()),
    ("Your account", "Settings", r"/settings/account", heading("Your account")),
    ("Change password", "Settings · Your account", r"/settings/account", lambda: page.get_by_role("button", name="Change password").is_visible()),
    ("Look", "Settings", r"/settings", lambda: page.get_by_role("button", name="Look").is_visible()),
    ("Users", "Settings", r"/settings/users", heading("Users")),
    ("Server", "Settings", r"/settings/server", heading("Server")),
    ("Server updates", "Settings · Server", r"/settings/server", in_view("#updates")),
    ("Server log", "Settings · Server", r"/settings/server", in_view("#log")),
    ("Drawing pages", "Settings", r"/settings/drawing", heading("Drawing pages")),
    ("Fonts and templates", "Settings · Drawing pages", r"/settings/drawing",
     lambda: heading("Drawing pages")() and all(w in page.locator("main").inner_text().lower() for w in ("fonts", "templates"))),
]
landed = {}
for title, where, path, shows in fixed:
    page.goto(base + "/settings")
    page.get_by_role("button", name="Search").click()
    finder.wait_for(timeout=10000)
    finder.get_by_role("combobox").fill(title)
    option = finder.get_by_role("option").filter(has=page.locator(".t", has_text=re.compile("^%s$" % re.escape(title)))).filter(has=page.locator(".s", has_text=re.compile("^%s$" % re.escape(where))))
    option.first.wait_for(timeout=10000)
    option.first.click()
    try:
        page.wait_for_url(re.compile(r"^[^?#]*%s([?#].*)?$" % path), timeout=10000)
        ok = False
        for _ in range(20):
            if shows():
                ok = True
                break
            page.wait_for_timeout(250)
    except Exception as e:
        ok = "%s" % e.__class__.__name__
    landed[title] = ok if ok is True else "%s at %s" % (ok, page.url.replace(base, ""))
check(all(v is True for v in landed.values()) and len(landed) == 24,
      "each of Search's fixed entries opens the page that holds it today and shows it: %s" % {k: v for k, v in landed.items() if v is not True})
page.unroute("**/ui/api/find?*")
# Glance: one screen without the rail for the tablet picked last: how it is, what needs you with the way to its
# fix, the facts, and the way to the full site
page.goto(base + "/glance")
page.locator("main.gl h1").wait_for(timeout=15000)
site = page.get_by_role("link", name="Open the site").get_attribute("href")
check(page.locator(".rail, header.top").count() == 0 and site.startswith("/tablet/") and page.locator(".gl-state").count() == 1 and page.get_by_text("home screen").count() == 1,
      "Glance is one screen without the rail, with the way to the tablet's page: %s" % site)
glance_id = site.split("/tablet/")[1].split("/")[0]
page.route("**/ui/api/needs", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps([
    {"id": "software:x", "tabletId": glance_id, "kind": "software", "title": "Stopped syncing after its software update", "why": "Reconnect sets it up again.", "fix": {"action": "reapply", "label": "Reconnect"}},
    {"id": "other", "tabletId": "another-tablet", "kind": "software", "title": "Not this tablet", "why": "", "fix": None}])))
page.reload()
page.get_by_text("1 thing needs you").wait_for(timeout=15000)
fix_href = page.locator(".gl .k-row", has_text="Stopped syncing").get_by_role("link", name="Reconnect").get_attribute("href")
check(page.get_by_text("Not this tablet").count() == 0 and fix_href.endswith("/cloud"), "Glance lists only this tablet's needs, each fix opening the page that asks for it: %s" % fix_href)
page.unroute("**/ui/api/needs")
# Welcome: an admin with no tablet yet lands on the steps to add one, with what they get, and no way back to a list
page.route("**/ui/api/devices", lambda r: r.fulfill(status=200, content_type="application/json", body="[]"))
page.goto(base + "/tablet")
page.wait_for_url("**/welcome", timeout=15000)
page.get_by_role("heading", name="Add your tablet").wait_for(timeout=15000)
check(page.locator(".add-tablet.first .add-steps").count() == 1 and page.get_by_role("link", name="Devices and apps").count() == 0
      and "back it up and add mods" in page.locator(".add-tablet").inner_text(),
      "an admin with no tablet starts on Welcome: the three steps to add one, and what they get")
page.unroute("**/ui/api/devices")
# the rail: the name, the four places as an icon and a word, and at its foot the dot, then "Server Online" and the
# version, its dot blue for an update; Search in the middle of the bar over the page, with its shortcut; the account menu at
# the bar's right; no look button in it. Narrow, the rail keeps the four places, each an icon over its word; a phone has
# them in the bar at the bottom and the server's dot at the top left. From 320 to 1600 px no page scrolls sideways
page.route("**/ui/api/admin/updates", lambda r: r.fulfill(status=200, content_type="application/json", body='{"available": "9.9.9", "auto": false}') if r.request.method == "GET" else r.continue_())
page.goto(base + "/settings")
page.locator(".rail .server-dot.update").wait_for(timeout=15000)
page.evaluate("() => { document.querySelector('.who-name').textContent = 'a-rather-long-account-name'; }")
widths = {}
for w in (1600, 1180, 1000, 900, 800, 761, 640, 481, 480, 390, 320):
    page.set_viewport_size({"width": w, "height": 700})
    page.wait_for_timeout(250)
    widths[w] = page.evaluate("() => [document.documentElement.scrollWidth - document.documentElement.clientWidth, document.querySelector('header.top').scrollWidth - document.querySelector('header.top').clientWidth]")
check(all(v == [0, 0] for v in widths.values()), "from 320 to 1600 px neither the page nor the bar over it scrolls sideways: %s" % widths)
four = ["Tablet", "Documents", "Connections", "Settings"]
rail = {}
for w in (1600, 1280, 900, 640, 375):
    page.set_viewport_size({"width": w, "height": 800})
    page.wait_for_timeout(250)
    search = page.get_by_role("button", name="Search")
    box = search.bounding_box() if search.is_visible() else None
    frame = page.locator("header.top").bounding_box()
    rail[w] = {
        "rail": page.locator(".rail").is_visible(),
        "places": [t.split("\n")[0].strip() for t in page.locator(".rail .places a .place-word:visible").all_inner_texts()],
        "icons": page.locator(".rail .places a svg:visible").count(),
        "bottom": page.locator(".bottom-places").is_visible(),
        "search": search.inner_text().split("\n")[0].strip() if box else "",
        "shortcut": page.locator(".find-open kbd").is_visible(),
        "centred": bool(box) and abs((box["x"] + box["width"] / 2) - (frame["x"] + frame["width"] / 2)) <= 2,
        "server": page.locator(".rail .server-top").inner_text().replace("\n", " ").strip() if page.locator(".rail .server-top").is_visible() else "",
        "dot": page.evaluate("() => [...document.querySelectorAll('.server-dot.update')].filter((e) => e.getClientRects().length > 0).length"),
        "dot_first": page.evaluate("() => { const t = document.querySelector('.rail .server-top'); return !t || t.firstElementChild.classList.contains('server-dot'); }"),
        "update": page.evaluate("() => [...document.querySelectorAll('a.server-update')].filter((e) => e.getClientRects().length > 0 && e.getAttribute('aria-label').includes('Update available: 9.9.9') && e.getAttribute('href').endsWith('/settings/server#updates')).length"),
        "sentence": page.evaluate("() => document.querySelector('.shell').innerText.replace(document.querySelector('main').innerText, '').includes('Update available')"),
        "account": page.get_by_role("button", name="Account menu").is_visible(),
        "look": page.get_by_role("button", name=re.compile("^Theme")).count(),
        "channel": page.locator(".server-channel").count(),
    }
    # the rail in both looks, for the pictures
    for look in ("dark", "light"):
        page.evaluate("(l) => { localStorage.setItem('theme', l); document.documentElement.dataset.theme = l; window.dispatchEvent(new Event('rm-theme')); }", look)
        page.wait_for_timeout(100)
        shot("rail-%d-%s" % (w, look))
    page.evaluate("() => { localStorage.setItem('theme', 'dark'); document.documentElement.dataset.theme = 'dark'; window.dispatchEvent(new Event('rm-theme')); }")
check(all(rail[w]["rail"] and rail[w]["places"] == four and rail[w]["icons"] == 4 and not rail[w]["bottom"] for w in (1600, 1280, 900, 640)),
      "from a wide window to 640 px the rail has the four places, each an icon and its word: %s" % rail)
check(not rail[375]["rail"] and rail[375]["bottom"], "a phone has the four places in the bar at the bottom, and no rail: %s" % rail[375])
check(all(re.fullmatch(r"Server Online v\d+\.\d+\.\d+", rail[w]["server"]) and rail[w]["dot_first"] for w in (1600, 1280, 900, 640)),
      "the rail's foot says Server Online and the version, the green dot before all of it: %s" % {w: rail[w]["server"] for w in rail})
check(all(rail[w]["search"] == "Search" and rail[w]["shortcut"] and rail[w]["centred"] for w in (1600, 1280, 900, 640)),
      "Search, with its shortcut, sits in the middle of the bar over the page: %s" % {w: (rail[w]["search"], rail[w]["shortcut"], rail[w]["centred"]) for w in rail})
check(all(rail[w]["dot"] == 1 and rail[w]["update"] == 1 for w in (1600, 1280, 900, 640))
      and all(not b["sentence"] and b["account"] and b["look"] == 0 and b["channel"] == 0 for b in rail.values()) and rail[375]["search"] == "Search",
      "with the rail, the server's dot, blue for the update and opening it, Search and the account menu stay in reach; no look button and no image line: %s" % rail)
# a phone's bar has no dot without a word: nothing while the server is fine, and the update is a tag on Settings, Server
check(rail[375]["dot"] == 0 and rail[375]["update"] == 0 and page.locator("header.top .server-line").count() == 0, "a phone's bar shows no unlabelled dot: %s" % rail[375])
page.goto(base + "/settings")
page.locator(".k-row", has_text="Server").locator(".k-tag", has_text="Update").first.wait_for(timeout=15000)
check(True, "Settings, Server has an Update tag when a newer release is out")
page.set_viewport_size({"width": 1280, "height": 800})
page.wait_for_timeout(250)
page.locator(".rail .server-version").hover()
tip = page.get_by_role("tooltip")
tip.wait_for(timeout=5000)
check("rmfakecloud" in tip.inner_text().lower() and "checked" in tip.inner_text(), "the line's tip says when the server answered and which build runs: %s" % tip.inner_text())
page.mouse.move(640, 400)
# the server stops answering: the dot turns red and the line says so
page.route("**/ui/api/version", lambda r: r.fulfill(status=200, content_type="text/plain", body="not an answer"))
# a page that comes back into view asks again at once
page.evaluate("() => document.dispatchEvent(new Event('visibilitychange'))")
page.locator(".rail .server-dot.down").wait_for(timeout=15000)
page.set_viewport_size({"width": 375, "height": 800})
page.wait_for_timeout(250)
check(page.locator("header.top .server-line").inner_text().strip() == "Offline" and page.locator("header.top .server-dot.down").is_visible(),
      "on a phone a server that does not answer shows as a red dot with the word Offline")
page.set_viewport_size({"width": 1280, "height": 800})
page.wait_for_timeout(250)
check(page.locator(".rail .server-top").inner_text().replace("\n", " ").strip().startswith("Server not answering") and page.locator(".server-dot.update").count() == 0,
      "when the server does not answer, the dot is red, over the update's blue, and the line says so: %r" % page.locator(".rail .server-top").inner_text())
page.unroute("**/ui/api/version")
page.evaluate("() => document.dispatchEvent(new Event('visibilitychange'))")
page.locator(".rail .server-dot.update").wait_for(timeout=15000)
page.unroute("**/ui/api/admin/updates")
# text from the server never widens a page: a 200-character word in every name, line and value still leaves no page
# scrolling sideways, on a phone or in a half-screen window (code and tables scroll inside their own box)
long_text = """() => { const w = document.createTreeWalker(document.querySelector('main'), NodeFilter.SHOW_TEXT); const ns = [];
  while (w.nextNode()) if (w.currentNode.textContent.trim() && !w.currentNode.parentElement.closest('button, .btn, .k-chip, nav, label, option, th, select, [role=tab], .k-label, .lead, td.num, td.tight')) ns.push(w.currentNode);
  for (const n of ns) n.textContent += ' ' + 'W'.repeat(200);
  const m = document.querySelector('main'); return m.scrollWidth - m.clientWidth; }"""
long_wide = {}
for long_path in ("/settings/users", "/settings/server", "/connections", "/documents", "/glance"):
    for w in (390, 800):
        page.set_viewport_size({"width": w, "height": 700})
        page.goto(base + long_path)
        page.wait_for_timeout(1200)
        wide = page.evaluate(long_text)
        if wide > 0:
            long_wide["%s at %d" % (long_path, w)] = wide
check(long_wide == {}, "a 200-character word from the server makes no page scroll sideways: %s" % long_wide)
page.set_viewport_size({"width": 1280, "height": 800})
