# Integrations

Integrations are other storage the reMarkable can browse, open files from and save to (reMarkable software 2.10 and
later), and, from software 3.17, messaging services that receive a page. Add them in the web ui under **Connections**,
**Add a connection**, which shows every kind; each kind opens a page of numbered steps that ends in **Save** or
**Connect**. They appear on every reMarkable of the account.

![Connections, with an Obsidian vault and Paprika connected](../screenshots/integrations.png)

Every integration's row says how it is doing, a coloured dot and a word: **On**, **Works**, **Can not connect** (with
why), **Sign in again**. A row opens the integration's own page: its settings, **Save**, and **Remove**, which asks
first. [Obsidian](obsidian.md) and [Paprika](paprika.md) have pages of their own.

The settings have no dropdowns: every choice is shown at once and the one in use is marked. A few short choices
sit beside the setting's name; longer ones are listed below it.

| Kind | What it connects to |
|---|---|
| WebDAV | Any WebDAV server, for example Nextcloud or ownCloud: `https://cloud.example.com/remote.php/dav/files/<user>/` |
| FTP | An FTP server: `ftp.example.com:21`, `ftpes://ftp.example.com` for TLS on the same port, `ftps://ftp.example.com` for TLS on port 990. Active transfers if the server needs them |
| NAS (SMB share) | A folder on a NAS or a Windows share, read only: its PDF and EPUB files to import (see below) |
| Folder on the server | A folder on the server's machine (see below) |
| Messaging webhook | Sends a page to an address of yours (see below) |
| Calendar (ICS) | Shows the events of a calendar feed on the reMarkable |
| Dropbox, Google Drive, OneDrive | Your account there, connected by signing in (see below) |
| Slack | Posts a page to a channel of your workspace (see below) |
| Obsidian vault | Keeps the reMarkable and an Obsidian vault in step ([obsidian.md](obsidian.md)) |
| Paprika | Shows the pantry, grocery lists and recipes of a Paprika account in the rmPaprika app on the reMarkable ([paprika.md](paprika.md)) |
| Mods (for the tablet) | Vellum's mods for a linked tablet, for administrators (see below) |

WebDAV is tested against Nextcloud, FTP against vsftpd with and without TLS, on every change. For a server with a
self-signed certificate (a NAS, often), tick **Accept an invalid TLS certificate**.

## Folder on the server

For safety, a folder on the server's machine cannot be added or changed from the web ui: a person with access to the
web ui could otherwise read any folder the server can. Add it to the account's `.userprofile`
([userprofile.md](userprofile.md)) while the server is stopped:

```yaml
integrations:
  - provider: localfs
    id: CHANGE_ME_UNIQUE_ID
    name: Books
    path: /data/library
```

`id` is any text that no other integration of the account uses; `path` is the folder as the server sees it (inside
the container, so mount it into the container first). The integration cannot reach outside that folder.

## NAS (SMB share)

The server reads the share itself over SMB 2 or 3, so nothing is mounted on its machine. Enter the NAS's address
(`nas.example.com`, `192.0.2.10`, or with a port, `192.0.2.10:4450`), the share's name, the folder in the share (empty
for all of it), and a user of the NAS with its password; `DOMAIN\user` signs in to a domain. **Test** signs
in and lists the folder, and says in a line what it found or why it cannot connect:

| It says | What to do |
|---|---|
| The NAS does not answer at ... | Check that the NAS is on, in the same network, and that the address is right. |
| The NAS at ... refuses the connection | Switch on file sharing (SMB) on the NAS, or add its port to the address. |
| Something answers at ..., but not as an SMB 2 or 3 file server | The address or the port points at another service. |
| The NAS offers only SMB1 | Switch on SMB2 or SMB3 on the NAS. |
| The NAS did not accept the user name or password | Check both; `DOMAIN\user` for a domain account. |
| The NAS does not let guests in | Enter a user of the NAS and its password. |
| The NAS account is locked or switched off, or its password has expired | Unlock it or change the password on the NAS. |
| The NAS has no share named ... | Enter the share's name as the NAS lists it, without slashes. |
| The folder ... is not on the share | Correct the folder, or leave it empty. |

The reMarkable lists the folder under **Import files**, with its subfolders and only its PDF and EPUB files, and
imports from it; it never writes to the NAS, and it cannot reach outside the folder. A folder of thousands of files
lists whole, and a file of up to 256 MB imports; a larger one is refused with a line that says so. Each step waits a few seconds at
most, so a NAS that is off makes the reMarkable say so instead of waiting. A NAS that offers only SMB1 is refused: turn
on SMB2 or SMB3 in its settings. The password is kept in the account's `.userprofile` like the other integrations'
passwords; the web ui only shows that one is saved, and leaving the box empty when editing keeps it. The dot before the
NAS's name says how its last test or use went.

## Mods

**Mods**, for administrators, installs, upgrades and removes the mods of
[Vellum](https://github.com/vellum-dev/vellum), the tablet's mod installer, on a linked tablet. A new server has no
mods. Adding **Mods** under **Connections** takes two steps: **Turn on mods** reads Vellum's mod list, then **Install
Vellum** puts Vellum on a linked tablet that has none, after a confirmation, with the installer of the release this
server pins ([vellum-cli](https://github.com/vellum-dev/vellum-cli#installation)); nothing restarts. Mods lives on the
tablet's own **Mods** tab, which is there once the connection is added and the tablet has xovi or Vellum, and goes
away when they are removed. Each mod says **Installed**, **Upgrade** or nothing when it is not
installed. **Install**, **Upgrade**, **Remove** and **Upgrade all** first show what they bring or take with them: dependencies, the newest version for the
tablet's software and model, and packages that exclude each other. Several packages chosen with their boxes install,
or are removed, after one confirmation that names them all. Its **Server packages** category lists Convert and Triple-tap,
each marked **Server package** with its project's icon: they install from Mods only, in the same plan as Vellum's
packages, and one that a software update broke says **Needs repair** and is installed again to repair it. Installing
a mod that needs a restart recommends Triple-tap, ticked the first time: it brings the mods back after a restart with
three presses of the power button. The other Server packages, the Send to vault patches, the rmPaprika app and Keep
awake, are on the tablet's **Tools** tab ([tablet-link.md](../remarkable/tablet-link.md#extras)) and need no Vellum.

At the top of the list are the search and **Settings**, the views as tabs (**Discover**, **Installed** with its count,
**Upgrades**), the categories with their counts (**All**, **Starred**, **Server packages**, then Vellum's), and what narrows
the list: the order (popular, recently updated, new, name), a developer, **Compatible only** and **Hide unmaintained**.
**Settings** opens the settings for mods on a page of their own: the daily look for upgrades, reading the mod list and the tablet again, and **Remove**, which removes the Mods connection. The
categories, developers, release dates and maintenance come from Vellum's package metadata and the downloads from its
statistics; both are unsigned, so they only sort and filter the list.

A package's name opens its page, beside the list on a wide window and over it on a narrower one. Its top shows the
README's pictures. **About** shows:

- whether it works on the tablet, and the models and software its newest version is for;
- its kind, author, licence, size, release dates and downloads;
- what it needs and what it excludes;
- links to its project and to support its developer.

**Versions** lists every version with the models and software it needs and whether it fits the tablet. **Readme**
and **Changelog** show the files Vellum's metadata links for it.

What fits comes from Vellum's signed index. The server reads a README, a changelog and the README's pictures from
`raw.githubusercontent.com` only, when a preview opens them; the browser asks this server alone. A picture must be
PNG, JPEG, GIF or WebP, at most 4 MB; a text at most 512 KB. Copies are kept in `mods/previews` in the data folder, at
most 64 MB, the oldest dropped first. The README's own HTML is left out, except its pictures. A README kept on
another host is shown as a link.

A tablet whose interface was started several times in the last 10 minutes holds Vellum back, as Vellum may start it
again. The page then says when the tablet lets it through. Where the tablet's link waits for that guard,
**Run it then** keeps the action on the server and runs it at the time the page shows, when the tablet's interface
stops while Vellum works. Before it runs, the server checks again that the administrator who asked still is one and
that the tablet is still theirs. **Cancel** drops it; pressed while it runs, that run finishes and nothing runs after
it. A newer request replaces the waiting one, and a restart of the server drops it. Other actions of a tablet can wait on the
server too: [tablet-queue.md](tablet-queue.md).

The server reads Vellum's package list itself and uses it only when its signature checks out against Vellum's key,
which is pinned in the server, and when it is not older than the list read before. Each plan reads the list again,
as the tablet does next. The package itself is installed by Vellum on the tablet, which checks it against the keys
the tablet holds. **Check for updates daily** reads it once a day and **Check now** at once; nothing
about the tablets is sent. The changes run on the tablet through the link
([tablet-link.md](../remarkable/tablet-link.md#vellum)). Removing the Mods connection asks what happens on the tablet: **Keep Vellum and the mods on the
tablet**, the default, changes nothing there; **Remove Vellum, keep the mods** removes Vellum's folder, with the program
of every package it installed there, and keeps xovi and its extensions; **Remove Vellum and its mods** removes Vellum
and every package it installed, with their settings and data, and restarts the tablet's app once. The server refuses
to remove Vellum while a package Vellum installed, such as Tailscale, may carry the link itself.

## Dropbox, Google Drive and OneDrive

These and Slack are not yet confirmed with a real account. They should work once set up; if one does not, please open
an [issue](https://github.com/MaymiPR/rmfakecloud-rs/issues/new/choose) with the provider, what you did, and the
server log around it, with tokens and addresses removed.

Each person connects their own account: **Add a connection**, the provider, a name, then **Connect**. The
provider asks you to sign in and allow access, and sends you back to the web app. The reMarkable then browses that
account's PDF and EPUB files and saves to it. Google Docs, Sheets and Slides are offered as PDF.

The server needs an app of its own at each provider, registered once by its administrator. Every app takes the same
redirect address, the web app's address followed by `/ui/api/integrations/oauth/callback`, for example
`https://rmfakecloud.example.com/ui/api/integrations/oauth/callback`. Providers accept a redirect address on HTTPS only.

For an administrator, a provider that is not set up yet opens a page that walks through its setup: the
pages to open, the redirect address of your server to copy, and two boxes for the app's keys that fill in the lines to
add to `.env`. The keys stay in the browser; the server reads them from `.env` after a restart.

| Provider | Register the app | Then set |
|---|---|---|
| Dropbox | In the [App Console](https://www.dropbox.com/developers/apps), create an app with **Scoped access** and **Full Dropbox**. On **Permissions**, tick `files.metadata.read`, `files.content.read` and `files.content.write`. On **Settings**, add the redirect address. [Dropbox's OAuth guide](https://developers.dropbox.com/oauth-guide) | `RM_DROPBOX_APP_KEY`, `RM_DROPBOX_APP_SECRET`: the app key and secret |
| Google Drive | In the [Google Cloud console](https://console.cloud.google.com/), make a project, enable the **Google Drive API**, set up the consent screen (external, then **Publish app**: an app left in testing loses its access after 7 days), and create an **OAuth client ID** of type **Web application** with the redirect address. [Google's guide](https://developers.google.com/identity/protocols/oauth2/web-server) | `RM_GOOGLE_CLIENT_ID`, `RM_GOOGLE_CLIENT_SECRET` |
| OneDrive | In the [Microsoft Entra admin center](https://entra.microsoft.com/), **App registrations**, **New registration**: accounts in any organizational directory and personal Microsoft accounts, a **Web** redirect address. Under **Certificates & secrets**, a new client secret. Under **API permissions**, the delegated Microsoft Graph permissions `Files.ReadWrite` and `offline_access`. [Microsoft's guide](https://learn.microsoft.com/en-us/onedrive/developer/rest-api/getting-started/graph-oauth) | `RM_ONEDRIVE_CLIENT_ID` (the application id), `RM_ONEDRIVE_CLIENT_SECRET` (the secret's value). For an app limited to personal accounts, `RM_ONEDRIVE_TENANT=consumers` |

The refresh tokens stay on the server, in each person's profile; the web app never sees them. Removing the integration
forgets them; to take the access back at the provider as well, remove the app in your account's settings there.
Microsoft's client secrets expire (after 24 months at most): renew it in time and restart the server with the new one.

## Slack

Pages the reMarkable shares go to one channel, posted by a Slack app of your own:

1. At [api.slack.com/apps](https://api.slack.com/apps), **Create New App**, **From scratch**, in your workspace.
2. Under **OAuth & Permissions**, add the bot token scope `files:write`, then **Install to Workspace**. Copy the **Bot
   User OAuth Token** (`xoxb-...`).
3. In Slack, invite the app to the channel (`/invite @your-app`), and copy the channel's id from its details.
4. In the web app, **Add a connection**, **Slack**: the token and the channel id.

The page is uploaded with Slack's [file upload methods](https://docs.slack.dev/reference/methods/files.getUploadURLExternal)
and posted with the comment "A page from the reMarkable". The handwriting is not transcribed; reMarkable's own Slack
integration does that with its own service.

## Messaging webhook

reMarkable built messaging for Slack: a page is sent, its handwriting transcribed, and both posted. A webhook
integration sends the page to an address of yours instead: an automation platform such as [n8n](https://n8n.io/) or
[Make](https://www.make.com/), or a service of your own, which then decides what happens to it.
