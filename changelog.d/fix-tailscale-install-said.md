### Fixed

- **Tablet actions** run to their end when the page that started them is reloaded or closed, and say how they
  ended on the tablet's timeline. Before, a reload during a long action such as installing Tailscale stopped it
  halfway with nothing said.
- **Timeline**: an action that was refused before it began, could not reach the tablet or waited on another action
  is on the tablet's timeline with the reason, and one that was running when the server stopped says so at its next
  start.
