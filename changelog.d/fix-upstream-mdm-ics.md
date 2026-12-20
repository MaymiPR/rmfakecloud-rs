### Fixed

- A reMarkable stays unmanaged: the device management poll is answered 404, as upstream does since its PR #526,
  instead of 204, which the tablet takes as enterprise-managed.
- A calendar event whose time zone is written as a fixed offset (`GMT-0700`, `GMT+05:30`) shows at its own time,
  not as UTC (upstream PR #525).
