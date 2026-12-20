### New

- `GET /ui/api/admin/health` gives an administrator the server's own health: each background task's last pass and
  errors, files of the server's state that could not be read, the data folder's free space, and each account's last
  good Obsidian pass.
- Each log line written while a request is answered ends with `req=<id>` (`"req"` in JSON), the same id for every
  line of that request.

### Fixed

- A web ui page whose live updates fell behind is told to read everything again (`{"kind": "reload"}` on the event
  stream), instead of missing changes silently.
- A state file that cannot be read is named in the log, in Needs you and in the server's health by the kind of fault
  and its line and column only, never by the value found there, which in a settings or link file can be a password
  or a token. An Obsidian account's error is kept the same way. A file refused on every request is logged once.
- A background loop that stopped on a panic is named by where it happened, in the log, in Needs you and in the
  server's health; the panic's words reach stderr only with `RUST_BACKTRACE` set.
- The server's health cuts a tablet's id in a file's path to its first 8 characters.
- The S3 backup leaves out the data folder's lock file `rmfakecloud.lock`.
