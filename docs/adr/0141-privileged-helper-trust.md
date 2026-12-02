# ADR 0141: Limit what the desktop can ask the privileged helper to run

## Status

Accepted

## Context

The helper runs as root, or as SYSTEM on Windows, and takes commands from an
unprivileged desktop. `StartSideTunnel` accepted any regular file as the
OpenVPN executable, so a program running as the user could gain full control of
the machine. On Windows the pipe was open to every local account. The profile
check was a list of forbidden words over raw text; `config` includes, quoted
names, `setenv opt`, loadable providers, and a loosely closed inline block all
passed it.

Two side tunnels shared one firewall mark and routing table, a tunnel that
stopped on its own stayed connected in the interface, and every published
runtime generation stayed on disk.

## Decision

- Accept only an executable named `openvpn` whose file and parent directories
  are root-owned and not writable by others. On Windows it must be under
  `Program Files`.
- Parse a profile once with OpenVPN's own quoting rules, accept only an
  allowlist of client directives and inline blocks, and run a copy rendered
  from that parse. Routes, DNS, scripts, and file-writing options are refused
  or left out. Relative key paths resolve from the imported profile's folder.
- Limit the Windows pipe to SYSTEM, administrators, and interactively signed-in
  users. Remove other users' write access to the helper's `bin` and `runtime`.
- Give every running side tunnel its own mark, table, and rule priority.
- `ListSideTunnels` reports live processes. The desktop drops a handle whose
  process ended, shows the reason on the card, and reloads routing. Its traffic
  stays blocked until it reconnects.
- Keep the running generation and the newest four, and remove the rest.
- Report the helper's TUN name; a Connect after a rename reinstalls the helper.
- Windows cannot signal a windowless process. Ask Mihomo to disable its TUN
  through the controller before ending it.
- Remove credential files that a crashed run left behind at the next start.

## Consequences

An OpenVPN build in a user-writable folder, including Homebrew's, is refused. A
profile with an uncommon directive is refused by name. The Windows pipe and
directory rules, and the controller request, need a check on a real Windows
host; unit tests cover their inputs only.
