### Improved

- The web ui has a top bar with four places, Tablet, Documents, Connections and Settings, and on a phone a bar at
  the bottom with the same four. A tablet's page has its name, a switch to another tablet and five tabs: Overview,
  Mods, Backups, Software and Tools. Old addresses such as `/devices`, `/integrations` and `/admin` lead to their
  new place.
- A dangerous action's dialog opens with Cancel focused, so Enter on a dialog just opened runs nothing. Unlink,
  Unpair, Restore, a software install, a slot switch and a reboot always ask first and are never queued.
