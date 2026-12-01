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
  `openvpn` executable. On Linux and Windows it opens OpenVPN Community.
- The amber "OpenVPN is not installed" banner always opens the OpenVPN
  page, including on a Windscribe card.
- The URL allowlist stays derived from the preset table; Windscribe reuses
  the OpenVPN row so it cannot drift.
- Use `/usr/bin/open` for macOS download links and check its exit status with
  a bounded async wait. Client download buttons show a toast if the handoff
  fails. Environment snapshots report whether the selected opener exists and
  include `external_url_opener_missing` when it does not.

## Consequences

Selecting Windscribe shows both links. On supported side-tunnel platforms,
Connect needs the OpenVPN binary, the profile, and any required service
credentials. The Windscribe GUI must stay closed. The download link opens
package information on macOS. Native side-tunnel routing on macOS requires
separate implementation because the current helper uses Linux interface and
policy-routing commands on Unix.
