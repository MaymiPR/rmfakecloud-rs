### Improved

- The Obsidian plug-in can ask for things through one file per request in `reMarkable/rmObsidian requests/`,
  instead of a list inside its settings file. The status file says `"requestFiles": true` so the plug-in knows the
  server reads them. Requests run in the order they were asked; of several Import files or Keep handwriting switches,
  the newest stands. The server deletes each file once its request is done, and leaves alone any file there that is
  not a request. A request file with no time, or one older than 30 days, is closed without being run, so one that
  comes back from a device offline for a month never runs twice. The settings file's `requests` list is still read,
  and the server no longer writes it.
- A done request's id stays in the status file for 30 days instead of the last 50 ids, up to the newest 2000. Ids done before this update
  count from the first pass after it.
