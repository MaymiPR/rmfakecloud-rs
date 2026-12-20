# Actions that wait for a tablet

An action that cannot run on a tablet now (the tablet is asleep, another action holds it, or its interface was
started too often in the last 10 minutes) can wait on the server and run when it can. Only an administrator queues
one, and only for a tablet that is paired to their account and linked to this server.

## When it runs

Each waiting action says when it may run:

- **back**: as soon as the tablet answers and nothing else runs on it;
- **at** a time: not before that time, at most 7 days ahead;
- **charged**: once the tablet's battery is at 50 % or more, or it is charging.

An action that starts the tablet's interface also waits until the interface may start again. The server looks once a
minute. One action runs at a time on a tablet, in the order they were queued. An action that waits longer than 7
days, or finds the tablet not ready 20 times, ends as failed and says why.

## What it checks

Before an action runs, the server checks again, as if it were asked now, that the administrator who queued it still
is one and that the tablet is still paired to their account and linked. An action whose account or tablet no longer
passes ends without running. A link action runs through the same code as a press on the tablet's page, with its own
checks.

At most 20 actions wait for one tablet. A newer request for the same action and settings replaces the one waiting.
**Cancel** takes a waiting action off; pressed while it runs, that run finishes and the action does not wait again.

The waiting actions are kept in `queue.json` in the data folder, so a restart of the server keeps them. An action
that was running when the server stopped ends as failed ("Not finished here"), and never runs a second time on its
own: look at the tablet before asking again. An action that ended stays listed for a day.

## What can wait

The actions of the tablet's page that change files or settings: restart the interface, apply the settings again,
install or update a piece (patches, triple-tap, rmObsidian, rmPaprika, the converter), repair a client's settings,
rebuild the hash table, fetch templates and fonts, reset the sleep screen, turn the tablet's updates off or on,
Re-enable and uninstall Vellum, and the package manager's install, remove and upgrade. Turning updates off or on,
uninstalling Vellum and the package manager's actions wait only once confirmed, as their press asks. When an action
comes due it is checked against this list again, so one kept from an older version of the server runs only as a new
request could.

A package manager action waits with every package its dialog showed. When it comes due, the server plans it again
from the tablet and runs it only when that plan changes no other package, counting the leftover dependencies Vellum
takes away by itself; otherwise it ends with "the tablet changed since this was asked: ask again", and nothing
changes on the tablet. On a tablet that is asleep or away, the Mods tab asks an update or a removal with the tablet's
last read and says so; an install, and a removal that another installed package needs, are asked only once the tablet
answers.

These never wait, and run only on a press of their own: Unlink, Forget this tablet, Unpair, Restore, installing a
software version, switching the software slot, and restarting the tablet.

## Update everything

The update plan lists, in the order they run, what a tablet can update: a backup first, then Vellum's packages, then
this server's pieces (triple-tap last), and a newer software version with the packages that have no version for it.
One confirmation runs exactly the steps listed, each through the same action as its own press, and stops at the
first that fails: a backup that fails stops it before anything changes. The software version is never part of the
run; installing it is its own confirmed press on the tablet's page. The plan has an id that stands for its exact
steps and versions, and a run of an id that no longer matches what the tablet can update is refused. Right before
Vellum's packages update, the server plans them again and stops the run when the packages or versions differ from
the ones shown. Before each step it checks again that the administrator who started the run still is one and the
tablet still theirs and linked. A run's progress is shown to the administrator who started it only, and is kept in
memory: after a restart of the server the run is gone from the page without an end, and nothing of it runs again.

## The interface

```text
GET    /ui/api/tablets/{id}/queue         the tablet's actions: waiting, running, and those that ended in the last day
POST   /ui/api/tablets/{id}/queue         {"action": "...", "args": {...}, "when": "back" | "charged" | "at:<RFC 3339 time>"}
DELETE /ui/api/tablets/{id}/queue/{n}     Cancel
GET    /ui/api/tablets/{id}/update-plan                   the plan, and the caller's run of it
POST   /ui/api/tablets/{id}/update-plan/{plan}/run        runs the plan with that id
```

A tablet that is not one of the administrator's linked tablets answers 404.
