# ADR 0143: Log a poll only when its outcome changes

## Status

Accepted. Narrows ADR 0013 and ADR 0010 for periodic polls.

## Context

`debug.log` is permanent. The interface polls traffic, connections, and network
status every one to thirty seconds, and each poll wrote a start, a result, and
often a third event. One host reached 4.8 GB; an open window added about 5 KB
every second. Real events were hard to find.

## Decision

- Polled commands use `trace_poll`: the first failure, a reminder every five
  minutes while it lasts, and the recovery. A success writes nothing.
- Health refresh markers and successful helper status requests are `debug`
  events, which the file filter leaves out. Failures keep their level.
- User actions, lifecycle steps, and other helper commands still log every
  start and result. The file is still never truncated or rotated.

## Consequences

The file grows with what happens, not with time. A missing poll event means the
poll kept its last recorded outcome.
