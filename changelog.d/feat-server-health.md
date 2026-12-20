### New

- `GET /ui/api/admin/health` gives an administrator the server's own health: each background task's last pass and
  errors, files of the server's state that could not be read, the data folder's free space, and each account's last
  good Obsidian pass.
- Each log line written while a request is answered ends with `req=<id>` (`"req"` in JSON), the same id for every
  line of that request.

### Fixed

- A web ui page whose live updates fell behind is told to read everything again (`{"kind": "reload"}` on the event
  stream), instead of missing changes silently.
