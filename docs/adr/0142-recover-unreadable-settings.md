# ADR 0142: Open the app when the settings file is unreadable

## Status

Accepted

## Context

A damaged or newer `config.toml` stopped application startup. Route pins
already had a recovery path; settings did not.

## Decision

- Keep a copy of each successful save as `config.toml.last-good`.
- On startup, set an unreadable file aside as `config.toml.corrupt` and use the
  last saved copy, or defaults when there is none. Other I/O errors still stop
  startup, because replacing the file would not fix them.
- Tell the user, log `settings.recovered` with a kind of failure only, and add
  a `settings_recovered` finding. A parser message can quote a password.
- Refuse a change to the controller, mixed, or DNS port, or to the TUN name,
  while the stack is up. Mihomo binds them once at start.

## Consequences

The user can always open BiFlow. Edits made by hand after the last save inside
the app are only in the `.corrupt` copy.
