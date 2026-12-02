# ADR 0138: Use maintained timestamp and URL dependencies

## Status

Accepted

## Context

The dependency gate reported an unmaintained direct dependency on `chrono`
and patched vulnerabilities in the transitive `url` and `cookie` crates.
Rule files, cloud cache metadata, and the desktop API already use textual UTC
timestamps that older installations and the frontend need to read.

## Decision

- Use `jiff::Timestamp` for wall-clock instants and its RFC 3339 Serde support
  for persisted rules, cached metadata, and serialized desktop state.
- Keep explicit `+00:00` offsets in manually formatted diagnostic timestamps
  and preserve the UTC naming format of Hiddify backups. Use the system time
  zone for the reported offset and the HTTP request midpoint for clock skew.
- Resolve `url` and `cookie` to their patched releases in `Cargo.lock` and run
  the existing RustSec gate with the current advisory database.

## Consequences

Rule documents and cloud metadata can be reopened in place. The regression
tests exercise previous RFC 3339 strings with UTC offsets and fractional
seconds, and verify that the desktop still emits date strings.
