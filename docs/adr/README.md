# Architecture decision records

Keep this index current. Add a new ADR for each non-obvious change, or update the existing ADR when the decision evolves.

| ID                                                             | Title                                                               | Status     |
| -------------------------------------------------------------- | ------------------------------------------------------------------- | ---------- |
| [0001](./0001-record-architecture-decisions.md)                | Record architecture decisions                                       | Accepted   |
| [0002](./0002-single-source-version.md)                        | Single-source application version                                   | Accepted   |
| [0003](./0003-testing-strategy.md)                             | Unit and e2e testing strategy                                       | Accepted   |
| [0004](./0004-in-app-third-party-install.md)                   | In-app Hiddify and Mihomo install                                   | Accepted   |
| [0005](./0005-cloud-rule-fail-safe.md)                         | Fail-safe Iran rule updates                                         | Superseded |
| [0006](./0006-linux-windows-packages.md)                       | Linux and Windows release packages                                  | Accepted   |
| [0007](./0007-done-gate-builds.md)                             | Build-and-test done gate                                            | Accepted   |
| [0008](./0008-tauri-async-runtime.md)                          | Explicit Tauri async runtime                                        | Accepted   |
| [0009](./0009-user-facing-readme.md)                           | User-facing README                                                  | Accepted   |
| [0010](./0010-runtime-observability.md)                        | Runtime and network observability                                   | Accepted   |
| [0011](./0011-logo-derived-palette.md)                         | Logo-derived palette                                                | Accepted   |
| [0012](./0012-tag-releases-and-deny.md)                        | Atomic tag releases and deny policy                                 | Accepted   |
| [0013](./0013-session-debug-log.md)                            | Permanent structured debug log                                      | Accepted   |
| [0014](./0014-windows-ci-line-endings.md)                      | Windows CI line endings and fsync                                   | Accepted   |
| [0015](./0015-dev-helper-noexec-run.md)                        | Dev helper binaries off noexec /run                                 | Accepted   |
| [0016](./0016-mihomo-relative-rule-paths.md)                   | Mihomo relative rule-provider paths                                 | Accepted   |
| [0017](./0017-empty-custom-providers-ready.md)                 | Empty custom providers are ready                                    | Accepted   |
| [0018](./0018-hiddify-egress-before-tun.md)                    | Probe Hiddify egress before TUN                                     | Accepted   |
| [0019](./0019-clippy-cfg-tail-expressions.md)                  | Clippy cfg tail expressions                                         | Accepted   |
| [0020](./0020-native-linux-windows-ci.md)                      | Native Linux and Windows CI                                         | Accepted   |
| [0021](./0021-shared-build-contract.md)                        | Shared local/GitHub build contract                                  | Accepted   |
| [0022](./0022-biflow-owned-rules.md)                           | BiFlow-owned rule distribution                                      | Accepted   |
| [0023](./0023-basic-mode-persistence.md)                       | Basic mode UI persistence                                           | Accepted   |
| [0024](./0024-signed-github-release-updater.md)                | Signed GitHub Release updater                                       | Superseded |
| [0025](./0025-paused-lifecycle.md)                             | Paused lifecycle and Hiddify keep                                   | Accepted   |
| [0026](./0026-linux-webkit-blank-view.md)                      | Linux WebKit blank-view workaround                                  | Accepted   |
| [0027](./0027-windows-debug-log-clear.md)                      | Windows debug.log clear and tests                                   | Accepted   |
| [0028](./0028-embedded-windows-rules.md)                       | Embedded Iran rules for portable Windows                            | Accepted   |
| [0029](./0029-packaged-helper-install.md)                      | Packaged privileged helper install                                  | Accepted   |
| [0030](./0030-no-background-console.md)                        | No background console or terminal                                   | Accepted   |
| [0031](./0031-local-github-actions-mirror.md)                  | Local GitHub Actions mirror                                         | Accepted   |
| [0032](./0032-fresh-hiddify-start.md)                          | Fresh Hiddify start                                                 | Accepted   |
| [0033](./0033-windows-platform-backend.md)                     | Windows platform backend                                            | Accepted   |
| [0034](./0034-bidirectional-route-pins.md)                     | Bidirectional route pins                                            | Accepted   |
| [0035](./0035-windows-reveal-and-helper-install.md)            | Windows debug.log reveal and helper install                         | Accepted   |
| [0036](./0036-windows-helper-task-xml.md)                      | Windows helper scheduled task XML                                   | Accepted   |
| [0037](./0037-windows-mihomo-controller-reachability.md)       | Windows Mihomo controller reachability                              | Accepted   |
| [0038](./0038-windows-tun-readiness.md)                        | Windows TUN readiness and clash alignment                           | Accepted   |
| [0039](./0039-complete-update-channels.md)                     | Complete update channels                                            | Accepted   |
| [0040](./0040-reliable-update-check.md)                        | Reliable update check                                               | Superseded |
| [0041](./0041-reliable-cloud-rule-sync.md)                     | Reliable cloud rule sync                                            | Accepted   |
| [0042](./0042-responsive-bottom-nav.md)                        | Responsive bottom navigation                                        | Accepted   |
| [0043](./0043-persistent-traffic-totals.md)                    | Persistent traffic totals                                           | Superseded |
| [0044](./0044-connect-installs-dependencies.md)                | Connect installs required services                                  | Accepted   |
| [0045](./0045-square-connection-glow.md)                       | Square connection glow                                              | Accepted   |
| [0046](./0046-persist-window-size.md)                          | Persist window size                                                 | Accepted   |
| [0047](./0047-three-viewport-layouts.md)                       | Three representative viewport layouts                               | Accepted   |
| [0048](./0048-input-context-menu.md)                           | Input context menu                                                  | Accepted   |
| [0049](./0049-state-aware-tray-menu.md)                        | State-aware tray menu                                               | Accepted   |
| [0050](./0050-connection-operation-lock.md)                    | Connection operation lock                                           | Accepted   |
| [0051](./0051-button-icons.md)                                 | Icons on every button                                               | Accepted   |
| [0052](./0052-in-button-connection-progress.md)                | In-button connection progress                                       | Accepted   |
| [0053](./0053-connect-button-glow.md)                          | Connect button availability glow                                    | Accepted   |
| [0054](./0054-curated-iranian-business-domains.md)             | Curated Iranian business domains                                    | Accepted   |
| [0055](./0055-clear-hiddify-system-proxy.md)                   | Clear Hiddify system proxy on pause/stop                            | Accepted   |
| [0056](./0056-live-mihomo-connections.md)                      | Live Mihomo connections in Diagnostics                              | Accepted   |
| [0057](./0057-github-releases-in-app-update.md)                | GitHub Releases in-app update                                       | Accepted   |
| [0058](./0058-direct-domain-nameserver-policy.md)              | DIRECT domain nameserver policy                                     | Accepted   |
| [0059](./0059-user-selected-direct-dns.md)                     | User-selected DIRECT DNS resolvers                                  | Accepted   |
| [0060](./0060-fake-ip-default-direct-dns.md)                   | Fake-ip is the default DIRECT DNS                                   | Accepted   |
| [0061](./0061-direct-domains-always-skip-fake-ip.md)           | DIRECT domains always skip fake-ip                                  | Accepted   |
| [0062](./0062-no-hiddify-system-proxy-while-running.md)        | No Hiddify system proxy while running                               | Accepted   |
| [0063](./0063-reject-quic-toward-vpn.md)                       | Reject QUIC toward the VPN                                          | Accepted   |
| [0064](./0064-windows-machine-wide-helper-staging.md)          | Windows machine-wide helper staging                                 | Accepted   |
| [0065](./0065-linux-vpn-doh-and-egress-probe.md)               | Linux VPN DoH and multi-path egress probe                           | Accepted   |
| [0066](./0066-reachability-diagnostics.md)                     | Reachability section in Diagnostics                                 | Accepted   |
| [0067](./0067-owned-side-tunnel-invariants.md)                 | OwnedSideTunnel invariants                                          | Accepted   |
| [0068](./0068-client-registry-and-egress-kinds.md)             | Client registry and egress kinds                                    | Accepted   |
| [0069](./0069-named-rule-lists.md)                             | Named rule lists                                                    | Accepted   |
| [0070](./0070-fail-closed-rule-level.md)                       | Rule-level fail-closed                                              | Accepted   |
| [0071](./0071-exact-subdomain-pins.md)                         | Exact subdomain pins, longest match wins                            | Accepted   |
| [0072](./0072-side-tunnel-profile-picker.md)                   | Native profile picker for side-tunnel files                         | Accepted   |
| [0073](./0073-pending-mihomo-settings-apply.md)                | Pending Mihomo apply after live settings                            | Accepted   |
| [0074](./0074-happ-discovery-and-hidden-google.md)             | Happ discovery and hidden Google hosts                              | Accepted   |
| [0075](./0075-windscribe-openvpn-download.md)                  | Windscribe also offers the OpenVPN installer                        | Accepted   |
| [0076](./0076-local-proxy-live-recovery.md)                    | Live recovery of local-proxy clients                                | Accepted   |
| [0077](./0077-multi-client-primary-and-hiddify-requirement.md) | Multi-client primaries and Hiddify requirement                      | Accepted   |
| [0078](./0078-fast-connect-and-egress-watchdog.md)             | Fast Connect and primary-egress watchdog                            | Accepted   |
| [0079](./0079-side-tunnel-helper-ipc-timeout.md)               | Side-tunnel helper IPC timeout                                      | Accepted   |
| [0080](./0080-dev-profile-mihomo-isolation.md)                 | Dev-profile Mihomo isolation                                        | Accepted   |
| [0081](./0081-live-connections-survive-route-apply.md)         | Live connections survive a route apply                              | Accepted   |
| [0082](./0082-enabled-client-pins-keep-group.md)               | Enabled-client pins keep the client group                           | Accepted   |
| [0083](./0083-pin-apply-hot-reloads-mihomo.md)                 | Pin apply hot-reloads Mihomo                                        | Accepted   |
| [0084](./0084-curated-iranian-cdn-isp-cidrs.md)                | Curated Iranian CDN/ISP CIDRs                                       | Accepted   |
| [0085](./0085-tehran-index-company-directory.md)               | Tehran Index company directory harvest                              | Accepted   |
| [0086](./0086-google-search-companion-pins.md)                 | Google Search companion pins                                        | Accepted   |
| [0087](./0087-windows-powershell-builder.md)                   | Native PowerShell Windows builder                                   | Accepted   |
| [0088](./0088-windows-helper-config-retry.md)                  | Retry locked Windows helper config writes                           | Accepted   |
| [0089](./0089-windows-helper-unique-config.md)                 | Use a unique config for locked helper files                         | Accepted   |
| [0090](./0090-skip-identical-locked-windows-payloads.md)       | Skip identical locked Windows payloads                              | Accepted   |
| [0091](./0091-faster-connect-and-visible-failures.md)          | Faster Connect and visible failure reasons                          | Accepted   |
| [0092](./0092-windscribe-openvpn-conflict-filters.md)          | Windscribe OpenVPN must not take the system route                   | Accepted   |
| [0093](./0093-windscribe-resolve-and-manual-connect.md)        | Resolve Windscribe through Hiddify, then connect it by hand         | Accepted   |
| [0094](./0094-remember-side-tunnel-address.md)                 | Remember a side-tunnel address without editing the profile          | Accepted   |
| [0095](./0095-package-helper-lifecycle.md)                     | Preserve Helper identity across package upgrades                    | Accepted   |
| [0096](./0096-client-removal-compensation.md)                  | Compensate client removal when route updates fail                   | Accepted   |
| [0097](./0097-rules-publish-before-memory.md)                  | Publish rule documents before replacing in-memory state             | Accepted   |
| [0098](./0098-signed-exact-release-updates.md)                 | Require exact signed packages before pausing connectivity           | Accepted   |
| [0099](./0099-openvpn-dco-and-card-errors.md)                  | OpenVPN 2.7 uses ovpn-dco, and client errors stay on the card       | Accepted   |
| [0100](./0100-reset-connections-on-default-route.md)           | Reset live connections when the default route reloads               | Accepted   |
| [0101](./0101-live-match-log-and-one-local-proxy-start.md)     | Log the live MATCH and start every local proxy the same way         | Accepted   |
| [0102](./0102-live-match-is-the-ui.md)                         | The UI shows the live MATCH rule                                    | Accepted   |
| [0103](./0103-ubuntu-2204-packages.md)                         | Ubuntu 22.04 is built beside Ubuntu 24.04                           | Accepted   |
| [0104](./0104-tap-route-needs-gateway.md)                      | A TAP side tunnel needs the OpenVPN gateway                         | Accepted   |
| [0105](./0105-egress-probe.md)                                 | Probe side-tunnel egress and replace an on-link TAP route           | Accepted   |
| [0106](./0106-drop-legacy-ncp-ciphers.md)                      | Drop legacy cipher negotiation before starting OpenVPN              | Accepted   |
| [0107](./0107-distinct-desktop-cargo-artifacts.md)             | Give desktop binary and library distinct Cargo artifact names       | Accepted   |
| [0108](./0108-windows-loopback-and-kubectl-bypass.md)          | Exclude Windows loopback from TUN routes                            | Accepted   |
| [0109](./0109-application-routes-in-list-management.md)        | Route running applications from List Management                     | Accepted   |
| [0110](./0110-environment-snapshot.md)                         | Log a host environment snapshot in every debug.log                  | Accepted   |
| [0111](./0111-traffic-overhead-and-staged-reload.md)           | Count user traffic once, reload from the staged copy, bound staging | Accepted   |
| [0112](./0112-windows-tun-keeps-ipv6.md)                       | Windows TUN keeps IPv6 so strict-route does not block ::1           | Accepted   |
| [0113](./0113-five-sections-with-tabs.md)                      | Five sections with tabs, and site routing on Home                   | Accepted   |
| [0114](./0114-macos-helper-security-and-dns-recovery.md)       | Authorize Unix helper peers and preserve macOS DNS recovery         | Accepted   |
| [0115](./0115-resolved-runtime-profile.md)                     | One resolved runtime profile owns profile-dependent resources       | Accepted   |
| [0116](./0116-windows-taskbar-speed.md)                        | Native Windows 11 taskbar rates from corrected session counters     | Accepted   |
| [0117](./0117-physical-interface-taskbar.md)                   | Complete physical adapter throughput in a compact tray-side widget  | Accepted   |
| [0118](./0118-ubuntu-panel-speed.md)                           | Physical adapter speeds beside the Ubuntu tray icon                 | Accepted   |
| [0119](./0119-speed-display-settings.md)                       | Dedicated speed display settings and units                          | Accepted   |
| [0120](./0120-release-network-on-quit.md)                      | Release the tunnel, DNS, and system proxy when BiFlow is not in use | Accepted   |
| [0121](./0121-restore-dns-without-loopback.md)                 | Restore macOS DNS without writing the tunnel resolver back          | Accepted   |
| [0122](./0122-macos-menu-bar-speed.md)                         | Stacked fixed-width menu bar speeds with the icon hidden            | Accepted   |
| [0123](./0123-publish-macos-release.md)                        | Publish the macOS disk image when the version reaches main          | Accepted   |
| [0124](./0124-pr-validation-and-safe-archives.md)              | Cross-platform PR validation and safe archive dependencies          | Accepted   |
| [0125](./0125-native-release-bootstrap.md)                     | Native release bootstrap on macOS and Windows                       | Accepted   |
| [0126](./0126-macos-updater-platform.md)                       | Publish the Apple Silicon disk image as an updater platform         | Accepted   |
| [0127](./0127-macos-update-relaunch.md)                        | Relaunch the replaced macOS app after the old process exits         | Superseded |
| [0128](./0128-macos-drag-install.md)                           | macOS disk image is a drag-to-Applications install                  | Accepted   |
| [0129](./0129-macos-update-downloads-only.md)                  | macOS update downloads a disk image and does not restart            | Superseded |
| [0130](./0130-resume-recovery-and-serialized-quit.md)          | Recover after unlock and serialize network release on Quit          | Accepted   |
| [0131](./0131-verified-macos-install-and-relaunch.md)          | Install and verify macOS updates before a user relaunch             | Accepted   |
| [0132](./0132-return-user-proxy-on-disconnect.md)              | Return the original live proxy after Disconnect                     | Accepted   |
| [0133](./0133-verified-network-restoration.md)                 | Preserve incomplete proxy restoration and verify network release    | Accepted   |
| [0134](./0134-native-network-release.md)                       | Verify native network release on Windows and macOS                  | Accepted   |
| [0135](./0135-serialized-native-lifecycle.md)                  | Serialize native release and budget lifecycle replies               | Accepted   |
| [0136](./0136-preserve-completed-proxy-handoff.md)             | Preserve a completed proxy handoff on repeated Stop and Quit        | Accepted   |
| [0137](./0137-inactive-host-dns-evidence.md)                   | Record classified host DNS answers while disconnected               | Accepted   |
| [0138](./0138-maintained-timestamps.md)                        | Use maintained timestamp and URL dependencies                       | Accepted   |
| [0139](./0139-hiddify-5-5-5.md)                                | Use Hiddify 5.5.5 for managed installation                          | Accepted   |
| [0140](./0140-hiddify-5-9-15.md)                               | Verify managed Hiddify 5.9.15 packages                              | Accepted   |
| [0141](./0141-privileged-helper-trust.md)                      | Limit what the desktop can ask the helper to run                    | Accepted   |
| [0142](./0142-recover-unreadable-settings.md)                  | Open the app when the settings file is unreadable                   | Accepted   |
| [0143](./0143-log-poll-transitions.md)                         | Log a poll only when its outcome changes                            | Accepted   |
| [0144](./0144-complete-failed-and-overlapping-operations.md)   | Finish what a failed or overlapping operation started               | Accepted   |
| [0145](./0145-site-patterns.md)                                | Route wildcard suffixes and regular expressions by hostname         | Accepted   |
