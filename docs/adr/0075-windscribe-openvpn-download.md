# ADR 0075: Windscribe also offers the OpenVPN installer

## Status

Accepted

## Context

Windscribe is an `OwnedSideTunnel` that launches the system OpenVPN binary
with a generated `.ovpn` (ADR 0068). The catalog row and missing-binary
banner used Windscribe's own download URL (`windscribe.com/getconfig`),
which is the config generator, not the OpenVPN installer. Operators who
already had a profile still had no in-app path to OpenVPN.

## Decision

- Windscribe catalog and card download rows list **Download OpenVPN** first
  (the same platform page as the OpenVPN preset), then **Get Windscribe
  config**. On macOS that link opens the Homebrew formula for the standalone
  `openvpn` executable. On Linux it opens OpenVPN's distribution package
  instructions. On Windows it opens the official Community installer page.
- The amber "OpenVPN is not installed" banner always opens the OpenVPN
  page, including on a Windscribe card.
- The desktop and environment snapshot check the standard Homebrew CLI paths
  for Apple Silicon and Intel Macs independently of the app's launch PATH.
  Under `/opt/homebrew` and `/usr/local`, discovery checks both
  `opt/openvpn/sbin/openvpn` and `sbin/openvpn`.
  Client cards refresh installation status when the window regains focus.
  On macOS the card and environment findings describe side-tunnel support
  separately from CLI presence. Homebrew discovery belongs to the desktop.
- The URL allowlist stays derived from the preset table; Windscribe reuses
  the OpenVPN row so it cannot drift.
- Use `/usr/bin/open` on macOS, `xdg-open` on Linux, and the Windows shell
  association via PowerShell. Pass the Windows URL as process environment data.
  Check launcher status asynchronously and show a toast when the handoff
  fails. On Linux, a launcher still running after the wait may own the browser
  process, so leave it running. Environment snapshots report opener availability.

## Consequences

Selecting Windscribe shows both links. On supported side-tunnel platforms,
Connect needs the OpenVPN binary, the profile, and any required service
credentials. The Windscribe GUI must stay closed. The download link opens
package information on macOS. Native side-tunnel routing on macOS requires
separate implementation because the current helper uses Linux interface and
policy-routing commands on Unix.
