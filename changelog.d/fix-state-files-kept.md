### Fixed

- A file of the server's own state that cannot be read (the queue, a tablet link, the Mods settings, the Obsidian or
  Paprika settings and state) is no longer replaced by empty state: it is kept aside as `<name>.broken-<time>`, logged,
  and listed under **Needs you**. One that is there but cannot be read at all, or that a newer server wrote, is left
  as it is and not used.
