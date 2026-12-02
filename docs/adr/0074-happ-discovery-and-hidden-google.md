# ADR 0074: Happ discovery and hidden Google hosts

## Status

Accepted

The Clients catalog opens Happ's official x64 Debian package on Linux and
its x64 setup executable on Windows. The publisher's macOS DMG is the
corresponding macOS destination.

## Context

Connect logged `happ is not running and its executable was not found` even
when the Debian package was installed. The GUI image is `/opt/happ/bin/Happ`;
PATH only exposes the lowercase symlink `/usr/bin/happ`. Discovery compared
the bypass token `Happ` exactly, so Auto never launched it and `google.com`
pins to that client stayed dark.

`google.com` is also a fixed Diagnostics probe (ADR 0066) and a common Happ
pin. Shipping that hostname in the production UI is undesirable; debug and
`./dev.sh` still need the probe.

## Decision

- Resolve Happ (and other `LocalProxy` presets) with a case-insensitive
  filename match on PATH, plus well-known install paths
  (`/usr/bin/happ`, `/opt/happ/bin/Happ`, `%LOCALAPPDATA%\Happ\Happ.exe`).
- Open Happ Desktop's official universal DMG on macOS from the client
  catalog and card. The project publishes the same asset for Apple Silicon
  and Intel. List the exact release URL in the preset catalog so the native
  opener authorizes it through the shared allowlist (ADR 0075).
- Probe `google.com` through Happ's SOCKS port when Happ is running,
  otherwise Hiddify. Other VPN probes keep the Hiddify-first order.
- Omit `google.com` and `*.google.com` from the Diagnostics **reachability**
  card in release / `import.meta.env.PROD` builds. Debug builds keep the
  probe. Live connections and Dashboard packets show whatever Mihomo is
  handling, including a user pin on `google.com`. Direct Rules always
  shows the pin.

## Consequences

A packaged Connect finds the distro Happ binary without a manual path on
the client card. Production reachability never renders the Google probe;
live connections still show Google hosts when they have traffic so a pin
can be verified.
