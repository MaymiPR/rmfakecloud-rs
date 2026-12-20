### Fixed

- A second server started on the same data folder stops at once with a plain message, instead of running every tablet
  action and Obsidian pass a second time.
- A slow disk or a long search pass no longer holds up the tablets' sync and the web ui: the database, the sync's
  root and blob writes, the library changes made from the web ui and the search's reading run beside the server's
  request handling.
