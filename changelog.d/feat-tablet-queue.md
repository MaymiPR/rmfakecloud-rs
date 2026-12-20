### New

- Tablets: an action that cannot run now can wait on the server and run when the tablet is back, at a time, or once
  it is charged (`/ui/api/tablets/{id}/queue`). It is checked again as if asked when it runs, runs once, and is kept
  across a restart of the server. Unlink, Unpair, Restore, a software install, a slot switch and a restart of the
  tablet never wait. See [tablet-queue.md](../docs/usage/tablet-queue.md).
