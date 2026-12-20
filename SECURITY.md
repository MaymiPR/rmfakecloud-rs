# Security

rmfakecloud-rs holds people's notes and documents, the passwords of their accounts (as hashes), and the key that signs
every login and paired reMarkable. A way to read, change or remove another account's documents, to sign in or act as
another account, to reach a file outside the data folder, or to make the server run something from the content of a
document, is a security bug.

Please report one privately with GitHub's **Report a vulnerability** button (Security tab > Advisories), not in a
public issue. Include the version or commit, how the server is run, and the steps that trigger it. Leave out your
own host names, addresses, tokens and documents.

Fixes go into `main` and the next release; only the newest release is supported (`latest` is that release, `edge`
follows `main`). A release's image has the release's
tag, for example `v1.2.0`.

After a report: an answer within 7 days, and a fix or a plan within 30. A fix is released before its details are
made public; the advisory then names the fixed version and credits the reporter, if they want that. How a fix is
made is in [CONTRIBUTING.md](CONTRIBUTING.md#security-fixes).

The image is `ghcr.io/maymipr/rmfakecloud-rs`, and each published image carries a GitHub build provenance attestation:
`gh attestation verify oci://ghcr.io/maymipr/rmfakecloud-rs:latest --repo MaymiPR/rmfakecloud-rs`. No other image and no
other download location is the project's.

`.env` (with `JWT_SECRET_KEY` and any passwords) and the data folder are secrets: keep both readable by their owner
only, and never attach either to an issue.

## The first link of a tablet

The tablet link puts this server's key on a reMarkable once, then uses only that key and the tablet's pinned host
key ([tablet-link.md](docs/remarkable/tablet-link.md#link-a-tablet)). The first link is the moment a mistake costs
the most, so this is what each way trusts:

- **USB** trusts the cable: the password goes only when the server's own end of the connection is in the USB network.
- **Tailscale** trusts the tailnet: the address belongs to the node Tailscale says it does, and Tailscale SSH lets
  this server in by the tailnet's own rules. No password is sent. The link's own port is reached on that same address
  and its host key pinned. Whoever runs the tailnet can change who answers.
- **Home network** trusts the home network for the one first link: trust on first use, as `ssh` does. The server
  checks the address (private, and on `RM_HOME_NETWORKS` or a network it reaches directly) and looks at the device (a
  Dropbear greeting, a password login offered to root). Those checks turn away an address on another network and a
  computer, printer or phone typed by mistake. They do not stop a router or another device that runs Dropbear with
  password logins, nor a device made to answer like a reMarkable: such a device answering first at the tablet's
  address receives the root password, and its key is pinned. The owner accepts that risk on the home network (the
  owner's decision): the page shows the key that answered in one line, and checking it over USB (**Check it**) is
  optional, with no tick box. A server in a container without `RM_HOME_NETWORKS` cannot tell the home network and
  takes any private address, silently. The guards that stay: private addresses only, the password used once and
  never kept, the key pinned and checked on every later connection, and the tries below. Where the risk matters,
  link over USB or Tailscale, and change the root password if in doubt.

First links are limited to 5 a minute for each account, each address as typed and each address a name is looked up
to, and only port 22 is tried. Every first read of the key answers after one fixed wait, a tablet found or not, and
one that finds no tablet gives one answer whatever the reason. Off the home network nothing is connected to and no
host key is read, kept or shown, and the password is not sent. The page shows a key's fingerprint only where the
password may go, and once a tablet is linked. A tablet not linked yet keeps the key its first read on the home network
saw for 10 minutes. Over Tailscale, the node must show a reMarkable's model, xochitl and root's
home before anything is written, and a typed `100.64.0.0/10` address is taken only from a server on a tailnet itself
or when Tailscale's resolver (`100.100.100.100`) names it with a MagicDNS name; a typed name is taken when it is a
full MagicDNS name, or on those same terms for the address it resolves to.
