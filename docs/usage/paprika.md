# Paprika

The server puts the pantry, the grocery lists and the recipes of a [Paprika](https://www.paprikaapp.com) account on the reMarkable.
It is the server of the [rmPaprika](https://github.com/MaymiPR/rmPaprika) app:

- **The lists on the reMarkable.** The rmPaprika app (an [AppLoad](https://github.com/asivery/rm-appload) app) shows
  the pantry and one tab per grocery list, grouped by Paprika's aisles.
- **Ticks both ways.** A tick on the reMarkable is a tick in Paprika on your phone a moment later; a change on a
  phone shows on the reMarkable by itself.
- **Moving and removing.** Out-of-stock pantry items go onto the default grocery list, purchased items go into the
  pantry, and ticked items can be deleted.
- **New items.** An item typed in the app goes onto the open grocery list or into the pantry, filed under its aisle:
  as Paprika's own ingredient list files it, then as you filed the same thing before, then by a built-in list of
  common groceries. An item the pantry already has out of stock is back in stock.

The app holds no data and no rules: it draws what the server sends and sends every tap back. Paprika stays the master
list.

## Connect

1. In a Paprika app, open **Settings**, **Cloud Sync**, and note the account it syncs with.
2. In the web app, **Connections**, **Add a connection**, **Paprika**. Enter that account's email address and
   password, then **Connect**.

The server signs in at Paprika before it keeps anything, and says so when Paprika refuses the login. The login is kept
on the server for your account only, in `users/<name>/paprika/config.json` (readable by the server alone); the
password is never shown again and never written to the log. The Paprika page opens; later, the **Paprika** row in
**Connections** opens it again. Each account of the server connects its own Paprika account.

## The app on the reMarkable

The app needs a reMarkable in developer mode with [xovi](https://github.com/asivery/xovi). It opens from AppLoad, or
from its own sidebar entry without AppLoad ([below](#the-sidebar-entry)). On a tablet linked to this server, the app
is a server package: the Paprika page's **rmPaprika app** row, and the tablet's **Tools**, install, update and repair
it. Without a linked tablet, the fold **Without a linked tablet** under **Account** walks through putting it there by
hand:

1. **Download rmPaprika** saves the app's zip from the release of
   [rmPaprika](https://github.com/MaymiPR/rmPaprika/releases) this server is made for, so the app and the server
   cannot drift apart. The step links the release's page, with its notes and checksums.
2. **Download config.qml** saves the app's settings file. It holds this server's address followed by `/paprika`, and
   a key made for the app. The key is shown once; the server keeps a fingerprint of it, not the key.
3. Give the reMarkable's address (`10.11.99.1` over the USB cable), open a terminal in the folder the two files are
   in, and run the commands shown. They use [tar](https://man.freebsd.org/cgi/man.cgi?query=bsdtar),
   [ssh](https://man.openbsd.org/ssh) and [scp](https://man.openbsd.org/scp) and ask for the reMarkable's SSH
   password (under **Settings**, **Help**, **About**, **Copyrights and licenses**). The zip's version is the one the
   page names:

   ```sh
   tar -xf rmpaprika-1.0.0-rc.1-remarkable.zip
   ssh root@10.11.99.1 "mkdir -p /home/root/.config/rmpaprika /home/root/xovi/exthome/appload"
   scp -r rmpaprika root@10.11.99.1:/home/root/xovi/exthome/appload/
   scp config.qml root@10.11.99.1:/home/root/.config/rmpaprika/config.qml
   ssh root@10.11.99.1 "chmod 600 /home/root/.config/rmpaprika/config.qml"
   ```

   The `tar` of Windows and macOS opens a zip. On Linux, use [unzip](https://linux.die.net/man/1/unzip) for the
   first line.
4. Open rmPaprika from AppLoad on the reMarkable. If it was open, close it and open it again.

### The sidebar entry

On software 3.29.1 with xovi, rmPaprika also opens from **Paprika** in the reMarkable's sidebar, without AppLoad. The
entry is a patch in xovi's `qt-resource-rebuilder` folder and the app is one file,
`/home/root/.local/share/rmpaprika/rmpaprika.qml`; both come from the sidebar package of the rmPaprika release this
server is made for. The server fetches that package from the release once, and the tablet's setup script
(**Settings**, **Devices and apps**, **Other ways to connect**, **Set up from a computer**, as [Setting up a reMarkable](../remarkable/setup.md) says) then offers to write both
files in its first step. The guide's third step says so when the server has the package; a release without one
(1.0.0-rc.1 and older) leaves the step out. `config.qml` is still copied as in step 3, with its `mkdir` line and the
last two. Restart xovi (`/home/root/xovi/start`) to load the entry. To remove it:

```sh
ssh root@10.11.99.1 "rm /home/root/xovi/exthome/qt-resource-rebuilder/rmpaprika-sidebar-3.29.qmd && /home/root/xovi/start"
```

The key is made once. To replace it, for example one someone may have copied: **Repair** on a linked tablet's Tools
writes a new key there, or disconnect Paprika and connect again, after which **Install** or **Repair**, or the
download above, makes the new one. The old key stops at once either way. The file's `tickedLast` and
`scrolling` are the starting values of the two choices on the app's own settings screen (ticked items go to the
bottom; long lists scroll instead of pages); a choice made in the app wins.

The app talks to the server at `/paprika/api/`, on the server's own address; it needs no other port.

Items are typed in the app. An app that still offers the pen (rmPaprika up to 1.0.0-rc.1) is told that adding with the
pen was removed when it sends a written line; everything else in it keeps working.

## The Paprika page

![The Paprika page: the status, the rmPaprika app and how often](../screenshots/paprika.png)

One page: how the sync with Paprika is doing and the **rmPaprika app** on each linked tablet, then **How often** and
**Account**.

| Part | What it does |
|---|---|
| Status | The account, when Paprika was last read, how many items the pantry and each list hold, and changes on their way to Paprika, with a dot and a word: **Works**, **The app is open**, or why not. A failed check, or a pause Paprika asked for, shows at the top of the page. **Check now** asks Paprika at once |
| rmPaprika app, on each linked tablet | Its version and its state in a word (**Installed**, **Update waits**, **Not installed**, **Stopped**), and one button: **Install**, **Update**, or **Repair**, which writes its `config.qml` again when its key no longer works and puts the app on again otherwise. Each restarts the tablet's interface once and asks first. On software the app was not tested on, **Open Tools** leaves the choice to the tablet's Tools. With no linked tablet the row says so and links **Devices** |
| How often, while the app is open | How often Paprika is asked whether something changed: every minute unless set otherwise, or **Only on refresh**: only when the app's refresh button is tapped |
| How often, while the app is closed | The same while nobody looks: every 15 minutes unless set otherwise, or never. The app asks Paprika when it opens |
| How often, an address after every good check | At most once a minute (an [Uptime Kuma](https://github.com/louislam/uptime-kuma) push monitor, for example), checked like every integration's address (see `RM_OUTBOUND_ALLOW` in [the settings](../CONFIGURATION.md)) |
| Account | **Change the login** signs in again; another account replaces the lists of this one. **Without a linked tablet**: the steps above, folded; open at first when no tablet is linked and no key was made. **Disconnect** asks first |

## How it treats Paprika

Paprika's cloud sync has no published API, and its servers refuse a client that asks too often. The server therefore
asks as little as it can:

- One small request says which lists changed; only those are downloaded.
- Taps made within two seconds go to Paprika as one upload, and Paprika's apps are told to fetch it.
- When Paprika answers "too many requests", the server leaves it alone for five minutes and then asks 15 seconds less
  often, up to every two minutes. Every half hour without a complaint takes 15 seconds off again. The app says until
  when the pause lasts; taps made meanwhile are kept and sent afterwards.
- A login Paprika refuses is not tried again until it is entered again or **Check now** is chosen.

A change made on the reMarkable shows there at once and is kept on the server until Paprika has taken it, also
through a restart of the server. Just before sending, the server reads the list from Paprika again and changes only
the fields changed on the reMarkable, so a rename on a phone meanwhile is kept. A change is dropped when Paprika
changed the same field or deleted the item since, or, for a change kept through a restart, when Paprika changed the
item at all. Sending that keeps failing is tried again later and later; after about four hours the changes are
dropped and the Paprika page says so.

### Recipes

The server reads the account's recipes, categories and cookbooks for the app, and changes a recipe only through the
small edits and the grocery lines below. Paprika lists
every recipe's hash and gives each recipe by a request of its own, so the server fetches only recipes whose hash
changed, 40 at a time with a short pause between them. A first read goes on where it stopped after a restart. It
reads the list again when Paprika's change counters for recipes, categories or cookbooks move, and at least every six
hours.

Each recipe's photo is kept as two small greyscale PNGs. The recipes are kept in `recipes.json`, and the photos in
`photos/`, both in the account's `paprika/` folder. A recipe moved to Paprika's trash is not shown.

Crossing off an ingredient or highlighting a step on the reMarkable is kept on the server only.

For cooking, the server finds the durations in each step ("12 min", "1 hour 20 minutes", "5 to 7 minutes"; a range
starts a timer at its shorter end) and the ingredients each step names. Timers started on the reMarkable are kept in
`timers.json`, at most 20, and never sent to Paprika. A running timer keeps when it ends and a paused one how long is
left, so a restart of the app, the reMarkable or the server does not lose one.

Scale & Convert on the reMarkable asks the server for a recipe scaled (`2`, `1/2`, `0.5` or `50%`, from 1/20 to
100 times) and in US or metric units. The server multiplies each ingredient's quantity, converts the unit at its
start (cups, spoons, ounces and pounds to millilitres, litres, grams and kilograms, or back) and writes the numbers
as a cook does: US amounts in halves, thirds, quarters and eighths, metric ones rounded. A line without a readable
quantity stays as it is. The servings scale with it. Nothing is saved: the recipe in Paprika is unchanged.

Add to groceries on the reMarkable puts a recipe's ingredients on a grocery list. The server lists each line, scaled and converted as shown, with its aisle. A line whose ingredient the pantry
has in stock, or that the list has already, starts unticked, as in Paprika. The chosen lines go onto the list filed
under their aisles and marked with the recipe, and reach Paprika like any other change from the reMarkable. Instead
of a list it has, the sheet can use a list named after the recipe: the server makes it, last in the lists' order,
when no list has that name, and Paprika gets the list before the lines on it.

Small edits on the reMarkable change one thing of a recipe at a time:

- its notes, rating, favourite, pin, categories, or prep, cook or total time;
- one line of its ingredients or one step, where an empty line removes it. The app names the line as the server gave it,
  and a line that has changed in Paprika since is left alone: the app shows the recipe as it is now.

Pinned recipes form a view of their own, so the reMarkable keeps them at hand while cooking.

The server reads the recipe from Paprika again just before each edit, so a change made on a phone meanwhile is kept.
It changes the one field, gives the recipe a new hash and saves it back, then tells Paprika's apps. Ingredients or
directions that hold formatting (HTML) are left to Paprika's own apps. The name, photo and the rest are not edited
here.

Disconnecting Paprika first sends the changes from the reMarkable that Paprika has not taken yet. When they cannot be
sent, it does not disconnect and says why. Otherwise it removes the recipes, photos and timers with the rest, and
forgets the app's key for good: connected again, the app on the tablet stops until Install or Repair gives it a new
key. If
reading the recipes fails, the lists go on as before and the recipes are tried again ten minutes later.

## Moving from the rmPaprika Server

The rmPaprika Server was the Python server this integration replaces. The two can run side by side: each is a client
of Paprika of its own. Running both doubles the requests to Paprika, so stop the old one once the app uses this
server.

1. Connect Paprika here and put the new `config.qml` on the reMarkable, as above. The app's `url` changes from the
   rmPaprika Server's address to this server's address followed by `/paprika`, and its token to the one made here.
2. Open the app and tick an item; it is ticked in Paprika on your phone a moment later.
3. Stop the rmPaprika Server, in its folder on the machine that runs it, with
   [`docker compose down`](https://docs.docker.com/reference/cli/docker/compose/down/):

   ```sh
   docker compose down
   ```
