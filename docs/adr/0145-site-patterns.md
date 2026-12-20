# ADR 0145: Route wildcard suffixes and regular expressions by hostname

## Status

Accepted in 6.4.0. Extends [0061](./0061-direct-domains-always-skip-fake-ip.md).

## Context

Pasted URLs lose their paths and queries. The same operation on a regular
expression discards escapes and optional groups. A wildcard suffix can also
be a public suffix that the ordinary pin parser correctly rejects.

## Decision

- Keep the existing domain and IP representations. Store a pattern as a
  separate target with its editable spelling, either `*.top` or `regex:…`.
  Revalidate on load. The form also accepts anchored regexes and slash
  literals. Only ordinary domains participate in DNS refresh and list probes.
- A leading `*.` consumes one or more labels, excluding the suffix itself.
  Normalize the suffix with IDNA. Match regexes case-insensitively against the
  ASCII host. Use anchors for whole-host matches.
- The shared regex subset allows classes, grouping, alternatives and counted
  ranges such as `[0-9]{1,3}`. Limit input to 512 printable ASCII characters
  without spaces. Reject empty matches, arbitrary commas, lookarounds,
  backreferences and repetitions of complex groups. This reduces the risk
  of expensive backtracking in the live matcher.
- Keep ordinary pins first in descending label count. Then try longest
  wildcard suffixes, then regexes in lexical order. Apply existing disabled
  client and fail-closed policies. Use the same order in diagnostics and
  the generated configuration on Windows, Linux and macOS.
- Emit `DOMAIN-REGEX` rules inline and use a classical inline provider for
  DIRECT patterns in the fake-IP filter and optional DNS policy. Keep
  pattern text out of the platform domain files and logs. Reuse the same
  matcher to reconnect matching live hosts when the user changes a pin.
