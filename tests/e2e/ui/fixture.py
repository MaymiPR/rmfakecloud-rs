# The browser, the page and the helpers every area uses.
# Run by ui.py in one namespace with the other areas, in its order: what an area before this one set up is here.

# Chrome as in CI; E2E_BROWSER names another Chromium channel where Chrome is not installed (msedge on Windows)
browser = p.chromium.launch(channel=os.environ.get("E2E_BROWSER", "chrome"), headless=True, args=["--no-sandbox"])
page = browser.new_page(viewport={"width": 1280, "height": 800})
errors = []
page.on("pageerror", lambda e: errors.append(str(e)))
page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
bad = []
page.on("response", lambda r: bad.append("%d %s" % (r.status, r.url)) if r.status >= 400 else None)

def shot(name):
    if shots:
        page.wait_for_timeout(300)
        page.screenshot(path="%s/%s.png" % (shots, name))

def remove_pick(what, where=None):
    # Manage's Remove tablet: its question lists Unlink, and Unpair and Forget under Advanced; picking one opens that
    # removal's own dialog, which this returns
    (where or page).get_by_role("button", name="Remove tablet", exact=True).click()
    choice = page.locator("dialog[open]", has=page.locator("h2", has_text=re.compile("^Remove tablet$")))
    choice.wait_for(timeout=5000)
    button = choice.get_by_role("button", name=what, exact=True)
    if not button.is_visible():
        choice.locator("details.k-fold summary", has_text="Advanced").click()
    button.click()
    asked = page.locator("dialog[open]", has=page.locator("h2", has_text=re.compile("^%s " % what)))
    asked.wait_for(timeout=5000)
    return asked

def icons_off():
    # the row icons of each visible list (a kit group of rows), brand tiles and plain icons alike: all on one column
    # at one size, or the rows whose icon is not
    return page.evaluate("""() => [...document.querySelectorAll('.k-group, .k-foldg-rows')].filter((g) => g.offsetParent).flatMap((g) => {
      const icons = [...g.querySelectorAll(':scope > .k-row > .ri, :scope > * > .k-row > .ri')].filter((i) => i.offsetParent).map((i) => {
        const b = i.getBoundingClientRect(), pic = i.querySelector('svg').getBoundingClientRect();
        return [i.closest('.k-row').querySelector('.t').innerText.trim().slice(0, 24), Math.round(b.left), Math.round(b.width), Math.round(b.height), Math.round(pic.left - b.left), Math.round(pic.width)];
      });
      if (icons.length < 2) return [];
      const [, l, w, h] = icons[0];
      return icons.filter(([, l2, w2, h2, inset, pw]) => Math.abs(l2 - l) > 1 || w2 !== w || h2 !== h || (pw >= w2 - 2 ? inset !== 0 : inset < 0 || inset + pw > w2)).map((i) => i.join(' '));
    })""")

def row(name):
    # a row of a table, or of My files and the trash, which are kit rows
    return page.locator("tr, .doc-row", has_text=name).first

def kind(name):
    # the kinds are a dropdown; one that needs setup first says so after its name
    page.locator("dialog button[name=provider]").click()
    page.locator("dialog [role=listbox] [role=option]").filter(has_text=re.compile("^" + re.escape(name) + r"( \(needs setup\))?$")).click()

def row_action(name, action):
    row(name).get_by_role("button", name="Actions for " + name).click()
    page.get_by_role("menuitem", name=action, exact=True).click()

def bar_action(name, action):
    # My files, the trash and the archive: the row alone is chosen, then the action is pressed in the bar above the
    # list, or in its More when the width put it there
    # an action still running clears the choice when it ends: wait for it first, so the choice made here stays
    page.locator(".docs-act .k-progress").wait_for(state="detached", timeout=15000)
    bar = page.locator(".docs-bar")
    for box in page.locator(".doc-row .lead input[type=checkbox]:checked").all():
        box.uncheck()
    row(name).locator(".lead input[type=checkbox]").check()
    page.locator(".docs-foot").get_by_text("1 chosen").wait_for(timeout=5000)
    button = bar.locator(".docs-bar-acts").get_by_role("button", name=action, exact=True)
    if button.count():
        button.click()
    else:
        bar.get_by_role("button", name="More", exact=True).click()
        page.get_by_role("menuitem", name=action, exact=True).click()
