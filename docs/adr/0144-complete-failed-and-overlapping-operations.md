# ADR 0144: Finish what a failed or overlapping operation started

## Status

Accepted

## Context

A timed-out Connect or Resume was dropped where it stood, with no rollback, so
a half-started tunnel could keep capturing traffic. A start whose reply was
lost was treated as never started. Two live rule changes could run together and
replace each other's prepared generation; the loser reverted the user's change,
and that revert could remove a newer one. A verified client handle kept its old
endpoint after the user moved the client to another port.

A reinstall of portable Hiddify replaced its folder, where that build keeps
subscriptions. On macOS discovery missed the application and stored the Linux
file instead.

## Decision

- Roll back a timed-out Start or Resume inside the stop budget, and report a
  failed rollback as an incomplete cleanup.
- Treat a start attempt as started for rollback.
- Apply live changes one at a time and check the phase after the wait. Undo a
  failed change only while it is still the latest revision.
- Saving settings drops local-proxy handles whose client was removed, disabled,
  or moved.
- Carry `hiddify_portable_data` into the new folder before the old one is
  removed; if that fails, restore the old folder. Diagnostics and Fresh Hiddify
  start use that folder for the portable build.
- macOS discovers `Hiddify.app`, accepts a plain file only when it is a macOS
  program, and opens the publisher's disk image instead of installing.
- Read KDE or GNOME proxy settings according to the session, with the Plasma 6
  or 5 tools that are installed.
- Write update scripts beside the privately staged package.
- Treat Mihomo's `null` connection list as empty.

## Consequences

A cancelled, timed-out, or failed start ends detached or says why it could not.
Waiting for another live change can delay a pin by up to 30 seconds.
