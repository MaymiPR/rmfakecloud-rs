# Obsidian

The server keeps a reMarkable and an [Obsidian](https://obsidian.md/) vault in step, the way
[rmObsidian](https://github.com/MaymiPR/rmobsidian) does, without a server of its own:

- **Notes to the reMarkable.** The notes of the vault folders you choose arrive on the reMarkable as PDFs the size of
  its screen, in its folder **Obsidian**, with the same folders below it. An edit in Obsidian redraws the PDF.
- **Notebooks to the vault.** The notebooks of the reMarkable folders you choose become notes in the vault's folder
  **reMarkable**: one note per notebook, one note per page with the page's image and its typed text.
- **Edits back.** Text typed into a page note goes onto that reMarkable page; a new page note named like the next page
  becomes a new page.
- **Editing a note on the reMarkable.** A sent note can be switched to a notebook holding its text, which the
  reMarkable's keyboard edits; what is typed there goes into the note. The switch back draws the PDF again.
- **Handwriting back.** Pages written or highlighted on a sent note are shown in that same note, in a section at
  its end.

The vault is read and written where [Self-hosted LiveSync](https://github.com/vrtmrz/obsidian-livesync) keeps it, in
its CouchDB database, so the vault must sync with LiveSync. End-to-end encryption and hidden file names are supported.

## Connect

1. In Obsidian, open **Settings**, **Self-hosted LiveSync**, **Setup**, and choose **Copy current settings as a new
   setup URI**. Pick a passphrase for the URI.
2. In the web app, **Connections**, **Add a connection**, **Obsidian**. Paste the URI and the passphrase picked in
   step 1 (not the vault's encryption passphrase), then **Connect**.

LiveSync offers a time-limited URI and a compatible one, and the server opens both. A time-limited URI opens until the
end of the week it was made, Thursday 00:00 UTC; after that, copy a new one.

When the database runs beside the server, for example as another container on the same Docker network, the server can
reach it by its own address there: open **The database is reached another way from this server** and give it, such as
`http://couchdb:5984`. The devices keep using the address in the URI.

The server opens the database before it keeps anything, and says what is wrong when it cannot: a database LiveSync has
not set up yet, a wrong passphrase, or an address the server cannot reach. The vault's address and keys are kept on the
server for your account only, in `users/<name>/obsidian/config.json` (readable by the server alone). The vault's
settings open; later, the **Obsidian** row in **Connections** opens them again.

Nothing syncs until you choose folders there.

## The Obsidian settings

![The Obsidian settings: the status, what needs you and what syncs](../screenshots/obsidian.png)

One page, in sections: the status, **Needs you** when something waits, **What syncs**, **When things disagree**,
**Kept for you** and **Advanced**. Lists and the folder tree open in a dialog. **Choose folders** changes nothing
until **Save**. A vault folder is listed once it holds a note, since LiveSync syncs notes, not empty folders. What
deletes or disconnects asks first.

| Part | What it does |
|---|---|
| Status | When it last synced, how many notes and notebooks sync, and a word: **Works**, **Syncing**, **Paused**, or what is wrong. A failed sync shows at the top of the page. **Sync now** starts a pass at once; **rmObsidian patches**, on each linked tablet, with **Install**, **Update** or **Repair** ([below](#the-switch-in-the-remarkables-menu)); **Pause everything** stops all syncing |
| Needs you, removals | More than five removals at once wait: so many can be a fault (a vault briefly empty) rather than your doing. **Look** lists them; **Allow** lets them go. A folder that is switched off counts: its notes' copies on the reMarkable, or its notebooks' notes in the vault, are removals too |
| Needs you, changed in both places | Notes changed on the reMarkable and in the vault before the two met. **Compare** shows both; keep one, or keep both (every line of either version, once, in order) |
| Waiting for the settings file | After a start, nothing is sent, brought in or removed until the vault's settings file is read: without it the server does not know which folders are chosen. **Recent activity** says so once; it goes on by itself when the file syncs, or when the settings are saved again |
| What syncs | The vault folders to send and the reMarkable folders to bring in (a folder follows its parent until you choose for it); **Show the vault under Import files**. Folded: the notes' text size and whether handwriting comes back; whether edits in the vault change the reMarkable, whether typed pages get an image, and whether the plugin shows list numbers as the reMarkable does; the menu entries on the tablet |
| When things disagree | When a note changes in both places: always ask; join and ask about the rest; or join and let the reMarkable or the vault win. What happens when a copy is deleted: keep the original, bring the copy back, or delete the original too. Removals go to the trash, or **Delete for good** |
| Kept for you | What no longer syncs, with **Sync again**; the vault's trash with **Restore**, and **Empty** |
| Advanced | The database; an address called after every good sync, at most once a minute (an [Uptime Kuma](https://github.com/louislam/uptime-kuma) push monitor, for example); **Recent activity**; **Disconnect**. The database and that address may be in the server's own network only for an administrator's account, or when `RM_OUTBOUND_ALLOW` names the host ([CONFIGURATION.md](../CONFIGURATION.md)) |

Every setting is written to the rmObsidian plugin's settings file in the vault (`reMarkable/rmObsidian settings.json`),
and the status to `reMarkable/rmObsidian status.json`, so the plugin, when installed, shows and changes the same
settings from inside Obsidian. The plugin is not needed. Both files are found whatever the case of their names. One
still named `rMObsidian`, from before the project's rename, gets the new name once. A vault that ignores case (LiveSync's
default) renames that file in place. A vault that keeps case gets a copy under the new name, and the old file is removed
once the copy reads back. When that vault holds both files with different settings, the newer one is used and the other
is kept as `reMarkable/rmObsidian settings.json.bak` (`.bak.2` and on when one is there already).

A pass runs when a reMarkable syncs, a few seconds after the vault changes, and every two minutes. A note is sent once
it has been still for 10 seconds, an edited page note after 3 seconds.

## What lands where

| On the reMarkable | In the vault |
|---|---|
| `Obsidian/<folders>/<note>`: a sent note | `<folders>/<note>.md` |
| A PDF you wrote on, replaced because the note changed: the new PDF, with what you wrote on the same pages | the note's **Handwriting** section shows the new PDF |
| `Obsidian/Archive/...`: copies with handwriting, kept when their folder stopped being sent | |
| `<folders>/<notebook>` | `reMarkable/<folders>/<notebook>/<notebook>.md`: your own text above **## Pages**, the list of pages below it |
| | `reMarkable/<folders>/<notebook>/<notebook> Pages/Page 01.md`: the page's image, then its typed text |
| | `reMarkable/<folders>/<notebook>/<notebook> Images/Page 01-<hash>.svg` |
| Handwriting on `Obsidian/<folders>/<note>` | the section **Handwriting** at the end of `<folders>/<note>.md`, showing each page written on from `reMarkable/Ink/<folders>/<note>/PDF.pdf` |
| Handwriting on a note edited as a notebook | the same section, showing `reMarkable/Ink/<folders>/<note>/Notebook page 02.svg` for each page written on; on **Back to PDF** the notebook is kept with the note on this server and its handwriting stays in the section |

### Handwriting in the note

What is written on a sent note's document is shown at the end of the note itself. The note keeps its name and its
place, and no other note or folder is made for it:

```markdown
(the note's own text)

%% reMarkable handwriting: made by the server, edits here are replaced %%
## Handwriting

Page 2
![[reMarkable/Ink/Notes/Trip/Notebook page 02.svg]]
%% end of reMarkable handwriting %%
```

- The two `%%` lines are comments in Obsidian and do not show when the note is read. Everything between them is the
  server's: it is written again whenever the handwriting changes, and it is never sent to the reMarkable, drawn into
  the PDF or taken for an edit of the note.
- Text above the section is the note. Text typed below it is the note's too, and is kept.
- Only a section as the server wrote it is replaced. One that was written in, or whose last `%%` line was deleted
  or retyped, is yours from then on: it stays in the note as text, and the handwriting is written in a new section
  at the end. The same goes for a line of your own that starts as a `%%` line of the section does, and for the
  lines quoted in a code block. The log says when a note has such a section.
- The server writes a note only over the text it read. A note that changed in the vault a moment before is left as
  it is and gets its section at the next pass.
- Deleting the section deletes no handwriting. The next pass writes it again while the document is written on.
  Erasing the handwriting on the reMarkable takes it out of the note.
- A notebook's pages are shown as images, a PDF's as the page of a PDF with the handwriting drawn on it. The files
  are in `reMarkable/Ink/`, in a folder named as the note is in the vault. They are kept beside the vault's own
  attachments, not among them, so the attachment folder holds only what was put there by hand.
- After a switch the section shows the handwriting of both forms, the one on the reMarkable first: `PDF, page 1`,
  `Notebook, page 2`.
- A note that is being written in Obsidian gets its section once it has been still for 10 seconds.

### Handwriting stays on the PDF

A note's PDF is drawn again whenever the note changes, and at **Back to PDF**. What was written on the PDF before is
put on the new one, each page's handwriting on the page of the same number. The handwriting does not move with the
text: where the note grew or shrank above it, it sits over other lines than before.

The note says when that has gone far. The server keeps the words that were on a page when it first saw handwriting
there. When fewer than half of the words on the page now and then are the same, the page's line in the
**Handwriting** section reads **Page 2 (the note's text on this page has changed a lot since you wrote on it)**.
The handwriting itself is not changed or moved. The line loses the remark when the page holds mostly the same
words again.

Handwriting has no page on the new PDF when its page lies past the new PDF's end, or was added on the reMarkable
between the PDF's own pages. That handwriting stays in the note, under **Earlier PDF, page N**, and the PDF it is on
is kept with the note on this server. The log's line for the note says which pages.

An earlier PDF is kept with the note only while it holds something of its own. The server compares its page files
(each page's strokes and typed text, and its text highlights) with those of the PDF that followed it:

- Every page file is on the PDF that followed, byte for byte and on the same page: the earlier PDF is not kept.
  Nothing written is lost, because all of it is on the PDF that followed.
- Any page file differs or is missing there: the earlier PDF stays kept with the note, whole. That is the case for handwriting with no page on the new PDF, and for a page changed or erased
  since.
- A kept PDF the server cannot read stays, and so does the one before it.

The PDF that follows the last earlier one is the PDF a switch brings back, when one is kept, and after it the
note's PDF on the reMarkable. The first pass after an update goes once through the earlier PDFs kept before this
rule, in the same way. The server's log names each note it dropped one for.

A page file the server cannot read as strokes (one that holds only typed text, or one in a format newer than the
server) goes onto the new PDF as it is, like any other.

When a note is deleted or no longer sent, the drawing of its document leaves the vault with it. What its
section showed of earlier documents (**Earlier PDF**, **Earlier notebook**) stays in `reMarkable/Ink/`. The documents
kept with a note that is no longer sent, or that is deleted in the vault, go to **Archive**.

### Handwriting from the PDF, in the notebook

**Edit as notebook** puts what is written on the note's PDF into the notebook. The notebook's first page is the
note's text. After it comes one page for each page of the PDF that has strokes on it, holding those strokes and
nothing else, at the width of the notebook's page. The reMarkable's layers menu names their layer after the page
they come from: **From the PDF, page 2**. The strokes are strokes: they can be erased, moved and added to.

**Back to PDF** puts them back onto their page of the PDF, and the PDF has the note's pages only:

- A page left as it was changes nothing on the PDF.
- A page where something was erased or added replaces the handwriting of its PDF page with what the page shows.
  The PDF as it was before stays kept with the note.
- A page with everything erased leaves its PDF page without handwriting.
- A page deleted on the reMarkable leaves its PDF page as it was.

While the note is a notebook, its **Handwriting** section shows those pages as the notebook's pages. Typed text on
a PDF page, and a page file the server cannot read as strokes, do not go into the notebook: they stay on the PDF
and return with it.

The reMarkable folders **Obsidian** and **Kitchen** (rmPaprika's recipes) are never brought into the vault. A notebook
whose note starts with the front matter `remarkable: frozen` is left as it is.

## Notes as PDFs

Obsidian's own syntax is drawn: embedded images and notes (two levels deep, a heading or a block of a note), wiki links
as their label, highlights, tags, callouts in their type's colour, check boxes, tables, footnotes, strikethrough and
code with colours. Maths is written with Unicode symbols (Greek letters, operators, fractions as a/b, simple sub- and
superscripts). Mermaid, Dataview and other plugin blocks need Obsidian to draw them; they show as written, under a
label. Images in PNG, JPEG, GIF, WebP and BMP are drawn; an SVG image shows as its name.

## Edits from the vault

Bold and italic reach the reMarkable a step after the words they mark (the reMarkable applies a formatting code only
to letters it already has), so a page with new bold words changes twice, about 10 seconds apart. Ticking a check box
ticks the boxes below it, as on the reMarkable. Handwriting on a page is never touched.

When the same page changed on the reMarkable too, the setting **When a note is changed on the reMarkable and in the
vault** decides: the reMarkable's version goes into the note and yours is kept beside it as `<note> (copy).md` until you
choose, or edits in different places are joined.

## Editing a note on the reMarkable

**Edit as notebook** (on the Obsidian page, in the plugin, or **Convert to notebook** on the reMarkable with the patch
below) swaps the PDF for a one-page notebook holding the note's text. Tables, images, code and other blocks the reMarkable cannot show are a
one-line stand-in such as `{table 1: shown in the PDF, edit it in Obsidian}`; they stay in the note as they are, also
when the stand-in is deleted. **Back to PDF** draws the PDF from the note as it is then; a notebook written on becomes
a PDF of the notebook as it looks, typed text and handwriting, and the notebook is kept with the note on this server,
off the reMarkable. **Edit as notebook** again brings that same notebook back with its handwriting; a note edited in
Obsidian meanwhile is typed into it, as any edit made in Obsidian is. A PDF written on is kept with the note in the
same way, and **Back to PDF** puts what was written on it onto the new PDF, page for page; the reMarkable never holds
a second copy of a note. The handwriting of either form stays in the note's
**Handwriting** section. A form kept this way is not listed on the **Archive** page. It goes there when its note is no
longer sent, or is deleted in the vault.

The plugin's **Edit as notebook** on a note that is not on the reMarkable yet (one written a moment ago, in a
folder that is sent) waits for the note to be sent and is carried out in that same pass. A switch that has waited
ten minutes is refused, and Recent activity says why.

Without the patch, the reMarkable's own tags do the same: tag the sent document `Edit` for a notebook, remove the tag
for the PDF.

### The switch in the reMarkable's menu

rmObsidian's patch for reMarkable software 3.29.1 (it needs [xovi](https://github.com/asivery/xovi) with
qt-resource-rebuilder) adds **Convert to notebook** and **Convert to PDF** under **More** for a held document, with
**Send to vault as PDF** and **Send to vault as PNG**; **Archive to server** is this server's Home cloud patch's, which
the menu entry needs (**Tablet**, its **Tools** tab, **Link to this server**, **Home cloud patches**). It asks this server, at your address
followed by `/obsidian`. With several documents selected, the entries take all of them: the server is asked for one
document after the other, and one notice at the end counts them and gives the reason for any that did not go. The
convert entries show when every selected document is of one kind.

On a tablet linked to this server, the menu entries are the server package **rmObsidian patches**. Its row on the
Obsidian page, above **Pause everything**, gives its version, its state in a word and one button: **Install**,
**Update**, or **Repair**, which writes its key again when the key no longer works and puts the entries on again
otherwise. Each restarts the tablet's interface once, and asks first; the tablet's **Tools** has the same. Without a
linked tablet, the fold **Menu entries on the tablet** puts them on by hand:

1. In the Obsidian settings, open **Menu entries on the tablet** and choose **Download the files**. Two files
   arrive: `config.qml`, which holds this server's address, a token made for it and the vault address its
   **Send to vault as PDF** and **Send to vault as PNG** send to; and `rmobsidian-3.29.qmd`, the menu entry itself.
   The entry is fetched from rmObsidian's repository at the commit this server is made for, so the two cannot drift
   apart; the step names that commit and links the file.
2. Give the reMarkable's address (`10.11.99.1` over the USB cable), open a terminal in the folder the two files are
   in, and run the commands shown. They use [ssh](https://man.openbsd.org/ssh) and [scp](https://man.openbsd.org/scp)
   and ask for the reMarkable's SSH password (under **Settings**, **Help**, **About**, **Copyrights and licenses**):

   ```sh
   ssh root@10.11.99.1 "mkdir -p /home/root/.config/rmobsidian /home/root/xovi/exthome/qt-resource-rebuilder"
   scp config.qml rmobsidian-3.29.qmd root@10.11.99.1:/tmp/
   ssh root@10.11.99.1 "cd /tmp && mv config.qml /home/root/.config/rmobsidian/ && chmod 600 /home/root/.config/rmobsidian/config.qml && mv rmobsidian-3.29.qmd /home/root/xovi/exthome/qt-resource-rebuilder/"
   ```

3. Restart xovi.

Once the reMarkable has used an entry, the fold says when. **New config.qml** replaces the old one, with the menu
entry beside it: the page asks before it makes one, since the file on the reMarkable stops working until the new one
is in its place. The
server answers the patch at `/obsidian/api/switch`; it needs no other port.

The entry asks for what the document becomes, a notebook or a PDF, so a tap repeated before the reMarkable has synced
changes nothing more. Each switch puts a new document in the place of the old one, which the reMarkable brings at its
next sync: close the document that was held.

The server checks a switch at once and carries it out once the reMarkable has sent what was written in the document
just before the tap: after its sync ends (a sync that ended up to 3 seconds before the request counts, since the
entry starts one first), or once it asked for the root hash and wrote nothing for 2 seconds. Nothing is converted
while the reMarkable is writing. Without a sync the switch is carried out after 20 seconds.

The answer to a held switch carries a `request`. `GET /obsidian/api/switch/<request>`, with the same token, tells what
became of it: `held` while it waits, then `done`, or `failed` with the reason, so a switch that fails after the
answer can be shown on the reMarkable. The server keeps the last 32 outcomes until it restarts.

A switch finds the form it brings back already on the reMarkable when an earlier switch left a copy of it beside the
other form. That copy is the same document, with whatever was written on it since, so it takes the place of the kept
form, and nothing is there twice.

While **Pause everything** is on, nothing is switched, since a notebook made then would not be kept in step with its
note. A switch that cannot finish, for example because the vault does not answer, leaves the note as it was, or sends
its PDF again at the next sync.

### Any PDF or notebook

The same two entries switch every PDF and notebook on the reMarkable, not only the notes sent from the vault.

- **Convert to notebook** on a PDF makes a notebook with one page for each PDF page. Each page holds its PDF page's text
  as typed text, read as it is and never as Markdown. It also holds the PDF page's handwriting in a layer named after
  that page ("From the PDF, page 2"). A page without text, as a scan has, is blank apart from its handwriting. The
  PDF leaves the reMarkable and is kept whole on the server.
- **Convert to PDF** brings that same PDF back, with the handwriting of each notebook page on its PDF page: what was
  there, what was written since, without what was erased. A PDF page that nothing changed on keeps its own file. On
  a page with highlights of the PDF's text, the notebook's new strokes go into a layer named "From the notebook" and
  the highlights stay. A stroke of the PDF's own erased in the notebook stays there when it shares a layer with a
  highlight, and the log says so.
- The notebook is kept on the server in turn, with what was typed in it, its pages of its own and its hidden layers,
  without the strokes that went onto the PDF. The next **Convert to notebook** brings it back with the PDF's handwriting
  as it is then. A switch there and back with nothing changed rewrites nothing.
- A notebook made on the reMarkable becomes a PDF of its pages, drawn with their templates and typed text. Its strokes
  are on the PDF's pages as strokes, so they can still be erased and moved; the notebook is kept and comes back the
  same way. A notebook brought into the vault keeps its notes there while it is a PDF, as an archived notebook does,
  and is brought in again once it is back.

A PDF locked with a password, or one that cannot be read, is refused with the reason, and nothing changes. Ebooks
and folders are not switched. The kept forms are in `switched/` of the account's folder on the server. **Pause
everything** does not hold these switches, as they are not kept in step with the vault.

## Archiving on the server

A document can go to this server's archive (the web app's **Archive**, where **Restore** brings it back), off the
reMarkable:

- in Obsidian with the rmObsidian plugin, **Archive on the server** in a note's right-click menu or the command
  palette, for a sent note or a note made from a notebook;
- on the reMarkable, **Archive to server** under **More**, for the held document or every selected one: it is
  this server's Home cloud patch's ([below](#the-home-cloud-panel-on-the-remarkable)), and asks this server at
  `/api/v1/archive` with the tablet's token. A menu entry of rmObsidian's from before has its own, which asks at
  `/obsidian/api/archive` with the switch's token; the Home cloud patch then hides its own.

The note it came from or went to stays in the vault and no longer syncs; it is listed under **Kept for you**, **No longer
synced**, where **Sync again** sends a new copy.

## Status and pause for the reMarkable

Two more addresses answer a patch on the reMarkable, such as a panel in its cloud settings. Each takes the tablet's
token of the Home cloud patch, or the switch's token, as `Authorization: Bearer <token>`:

- `GET /api/v1/status` (also `/obsidian/api/status`) answers `{"ok": true, "version": "..."}` to anyone, and nothing
  about an account. With a token, for an account with a vault, it adds `"paused"`: whether **Pause everything** is
  on. A token the server refuses gets 401.
- `POST /api/v1/pause` (also `/obsidian/api/pause`) with `{"paused": true}` or `{"paused": false}` turns **Pause
  everything** on or off, as the Obsidian settings do, and answers `{"ok": true, "paused": ...}`. The log says it was
  asked for from the reMarkable. An account without a vault gets 404.

## From the reMarkable into the vault's inbox

Two ways put what the reMarkable draws itself into the vault, under `Inbox/reMarkable/`, with no setup on this
page. A file of the same name already there is never written over: the new one gets a number.

- **Send to vault:** rmObsidian's **Send to vault as PDF** and **Send to vault as PNG** under **More**
  ([the switch in the reMarkable's menu](#the-switch-in-the-remarkables-menu)).
- **Send by email:** on the reMarkable, **Share**, **Send by email** to the vault address, `obsidian@vault.invalid`
  unless the server sets another ([CONFIGURATION.md](../CONFIGURATION.md#sending-to-the-obsidian-vault)). The PDF,
  PNG or SVG the reMarkable makes arrives as it is, with its ink exactly as the reMarkable shows it. The reMarkable
  remembers the address after the first time. With a vault linked, the reMarkable is offered **Send by email** even
  when the server has no SMTP; other recipients of the same email need SMTP.

The pages of a notebook sent as PNG are one note, `Inbox/reMarkable/<name>.md`, that shows them in order, each page
its own paragraph with an empty line between, with the images in the one folder `Inbox/reMarkable/attachments/` as
`<name> page 1.png` and on; a name already taken puts the same number after the name of the note and of all its
pages. Import files on the reMarkable does not list that folder.

## The vault under Import files

**Show the vault under Import files**, in the Obsidian settings, is on once a vault is connected. The reMarkable
then lists the vault, named Obsidian, under **Import files**, read through the same link as the sync, an end-to-end
encrypted vault included. The reMarkable fetches its list when it starts and when it wakes, so a change shows after
it next wakes:

- its folders and the PDF and EPUB files in them, which open and import like any other; notes are not listed;
- nothing in `.obsidian/`, `.trash/` or any other folder or file whose name starts with a dot, and nothing outside
  the vault: such a path is refused;
- what the reMarkable saves to it goes into `Inbox/reMarkable/`, whichever folder was open, under its own name; a
  file of that name already there is kept and the new one gets a number.

A vault the server cannot read, for example after the passphrase changed, is refused with the reason, such as
"cannot decrypt: wrong passphrase, or damaged data".

## The Home cloud panel on the reMarkable

[`tablet/homecloud-3.29.qmd`](../../tablet/homecloud-3.29.qmd) changes the reMarkable's **Settings**, **Cloud**,
for software 3.29.1 with [xovi](https://github.com/asivery/xovi) and its qt-resource-rebuilder, and adds **Archive to
server** under **More** for held documents. It needs no Obsidian piece on the tablet. The page reads:

1. **Home cloud**: the reMarkable's own **Cloud connection** panel under this name, its **Check sync** button
   labelled **Sync now**. What the button does and the sync result it shows stay the reMarkable's. Its description
   is this server's line: `rmfakecloud: online (1.1.0, 450659f)` with the version and the commit the image was built
   from, `rmfakecloud: syncing (...)` while the reMarkable syncs, or that the server refused the token, cannot be
   reached (`offline`) or answered with an error.
2. **Obsidian sync**: how the account's Obsidian sync stands, for example `LiveSync: connected, last sync 2 min
   ago`. The state is `connected`, `syncing` (a pass is running), `paused`, `the last sync failed`, `cannot reach
   the database` or `starting`; the last sync is the last pass that finished without an error since the server
   started, within the hour as minutes ago, else as a clock time. The switch is on while the sync runs and off while
   it is paused: it is **Pause everything**.
3. **Paprika sync**: how the account's [Paprika](paprika.md) sync stands, for example `Paprika: connected, last
   sync 2 min ago`; also `syncing`, `cannot reach Paprika`, that Paprika refused the login or asked for fewer
   requests, or `starting`. It has no switch.

The page and **Archive to server** read the address and the tablet's token from
`/home/root/.config/homecloud/config.qml`, which the [tablet link](../remarkable/tablet-link.md) writes with the
patches; a tablet set up before reads rmObsidian's `config.qml` instead. Without either the panel keeps the
reMarkable's own description. **Obsidian sync** shows only when the server answers with the account's Obsidian
state, which only an account with a linked vault has. **Paprika sync** shows only for an account that also has
Paprika connected; the server says only which state it is in, never anything of the Paprika account.

The page asks the server (`GET /api/v1/status` with the token) when it opens and every 30 seconds while it stays
open. The link's **Install patches** installs it with its `config.qml`; by hand, copy it into qt-resource-rebuilder's
folder and restart xovi:

```sh
scp homecloud-3.29.qmd root@10.11.99.1:/home/root/xovi/exthome/qt-resource-rebuilder/
```

## A state file that cannot be read

The server keeps what it synced in `users/<name>/obsidian/state.json` and `users/<name>/notes/records.json`, and
writes each only when it changed. When one of them is there and cannot be read (a cut-off write, a damaged disk),
the vault's sync does not start: the Obsidian page shows the file's name and the reason, and the file is left as it
is. Put a good copy in its place, or move the file away to start without it; without it every note is sent and
every notebook brought in again.

## The log

Every change the integration makes is a line in the server's log, also with `LOGLEVEL=warn`, and each line names what
it was made for in square brackets: `pass 12` (a sync pass), `menu 3f9a1c` (a request from the reMarkable's menu),
`web 77b0e2` (the web app) or `plugin request <id>` (the plugin). A request is logged as it comes in (`asked for:`)
and as it is answered, and every document made, moved, archived, trashed or deleted between the two is logged with
its id:

```text
obsidian (alice) [menu 3f9a1c]: asked for: switch document 0f3a9c1e-... to notebook
obsidian (alice) [menu 3f9a1c]: document 0f3a9c1e-...: deleted ("Obsidian/Notes/Trip")
obsidian (alice) [menu 3f9a1c]: document 5b7d2e40-...: made, a notebook at "Obsidian/Notes/Trip"
obsidian (alice) [menu 3f9a1c]: Edit: Notes/Trip.md: now a notebook on the reMarkable (0 table(s), image(s) or other blocks shown as stand-ins)
obsidian (alice) [menu 3f9a1c]: answered: document 0f3a9c1e-... is switched to notebook
```

The lines hold the names of notes, documents and folders. They never hold a token, the address called after a sync,
the vault's keys or what a note says. `LOGLEVEL=error` leaves them out.

## Moving from the rmObsidian Server

The rmObsidian Server and this integration must not run at the same time on one vault: stop the rmObsidian Server
before you connect the vault here. Its state is not brought over: this integration keeps its own from the first
sync. The tablet patch keeps working with a token made here.

## Removing

A copy on the reMarkable goes to the reMarkable's own trash; in the vault, to `reMarkable/Trash`, emptied after 30 days.
**Delete for good**, once agreed to, deletes instead. A document with handwriting on it, and a note's notebook, is
never removed that way: when its note is deleted in the vault or its folder is switched off, it moves to
`Obsidian/Archive`. A note renamed or moved in the vault keeps its document on the reMarkable, which takes the new
name or folder with everything written on it; the server knows the note again by its text, so a note renamed and
changed at once counts as one note deleted and a new one.
Switching a folder off removes its copies at once; anything that disappears is planned and carried out at the end of a
pass.

**Disconnect** stops the syncing and forgets the vault's keys. Notes and notebooks stay where they are; what was synced
is remembered, so connecting again carries on.
