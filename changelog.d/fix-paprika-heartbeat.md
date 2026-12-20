### Fixed

- **Paprika** and **Obsidian** call the heartbeat address once a minute while the sync works, between reads too, so a
  push monitor no longer shows them as down while they wait. The calls stop while the sync fails, and an answer
  other than 2xx is logged as a failure.
