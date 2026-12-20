### Fixed

- A Server package's row keeps its name readable while a press's progress or result shows: the result goes on its own
  line under the name, in Tools and in Mods.
- While an action on a Server package runs, its row says so ("Installing · 4 min") on any page that opens, and its
  buttons are off with the reason, so nothing is queued behind the same package.
- The timeline says when an action starts, and a press refused because another action holds the tablet no longer
  writes an error there; the server log says it instead.
- A refusal names the running action in words ("installing Tailscale"), and "When something is off" says what runs
  rather than "Nothing needs you".
- Tailscale's programs are sent while the tablet's answer is read: a tablet that refuses them before it reads them
  says why at once, instead of the install waiting ten minutes and saying the tablet did not answer. A send that
  stops moving ends after two minutes, the whole send after 30. The row shows the bytes sent, and a failure and the
  log name the step and how much was sent.
