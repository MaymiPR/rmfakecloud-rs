### Fixed

- An error that stops one request or one pass of a background task (the queue, search, Obsidian, Paprika, Mods and
  update checks, the S3 mirror) no longer stops later requests or ends the task: the request is answered 500, the task
  goes on after a short pause, and an administrator sees it under **Needs you**.
