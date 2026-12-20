import { expect, test, type Page } from "@playwright/test";
import { createServer } from "node:http";

async function openFresh(page: Page, mode: "basic" | "advanced" = "advanced") {
  await page.goto("/");
  await page.waitForFunction(
    "typeof window.__BIFLOW_RESET_MOCK === 'function'",
  );
  await page.evaluate(
    ([nextMode]) => {
      window.__BIFLOW_RESET_MOCK?.();
      localStorage.setItem("biflow-ui-mode-v1", nextMode);
    },
    [mode],
  );
  await page.reload();
  await expect(page.getByRole("radio", { name: "Advanced" })).toBeVisible();
}

function connectButton(page: Page) {
  return page.locator("[data-connection-action='connect']");
}

function disconnectButton(page: Page) {
  return page.locator("[data-connection-action='disconnect']");
}

async function expectNoDocumentOverflow(page: Page) {
  const overflow = await page.evaluate(() => ({
    horizontal:
      document.documentElement.scrollWidth >
      document.documentElement.clientWidth,
    vertical:
      document.documentElement.scrollHeight >
      document.documentElement.clientHeight,
  }));
  expect(overflow.horizontal).toBe(false);
  expect(overflow.vertical).toBe(false);
}

function nav(page: Page, name: string) {
  return page
    .getByRole("navigation", { name: "Primary navigation" })
    .getByRole("button", { name, exact: true });
}

/** Opens one of the five sections, and optionally one of its tabs. */
async function goTo(page: Page, name: string, tab?: string) {
  await nav(page, name).click();
  if (tab) {
    await page.getByRole("tab", { name: tab, exact: true }).click();
  }
}

/** The add-site bar on Home and Routing: host, route, Add. */
async function addSite(page: Page, host: string, route: string) {
  await page.getByLabel("Site or IP").fill(host);
  await page.getByRole("radio", { name: route, exact: true }).click();
  await page.getByRole("button", { name: "Add", exact: true }).click();
}

/** Home keeps component detail behind the Health tile. */
async function openHealth(page: Page) {
  const toggle = page.getByRole("button", { name: /^Health/ });
  if ((await toggle.getAttribute("aria-expanded")) !== "true") {
    await toggle.click();
  }
}

async function installMissing(page: Page) {
  await openHealth(page);
  const install = page.getByRole("button", { name: "Install", exact: true });
  while ((await install.count()) > 0) {
    const before = await install.count();
    await install.first().click();
    await expect(install).toHaveCount(before - 1);
  }
}

async function walkAdvancedPages(page: Page, labels: string[]) {
  for (const name of labels) {
    await nav(page, name).click();
    await expectNoDocumentOverflow(page);
  }
}

test.describe("primary BiFlow flows", () => {
  test("opens localhost in the browser on an operating-system-assigned port", async ({
    page,
  }) => {
    const server = createServer((_request, response) => {
      response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      response.end("<main><h1>BiFlow localhost probe</h1></main>");
    });

    await new Promise<void>((resolve, reject) => {
      server.once("error", reject);
      server.listen(0, "::", resolve);
    });

    const address = server.address();
    if (!address || typeof address === "string") {
      await new Promise<void>((resolve, reject) => {
        server.close((error) => (error ? reject(error) : resolve()));
      });
      throw new Error("localhost probe did not receive a TCP port");
    }

    try {
      await page.goto(`http://localhost:${address.port}`);
      await expect(
        page.getByRole("heading", { name: "BiFlow localhost probe" }),
      ).toBeVisible();
    } finally {
      await new Promise<void>((resolve, reject) => {
        server.close((error) => (error ? reject(error) : resolve()));
      });
    }
  });

  test("installs missing apps, connects, and splits traffic", async ({
    page,
  }) => {
    await openFresh(page);
    await expect(
      page.getByRole("heading", { name: "Not connected" }),
    ).toBeVisible();
    const statusBar = page.locator("footer[role='status']");
    await expect(statusBar).toContainText("Internet connected");
    await expect(statusBar).toContainText("198.51.100.24");
    await expect(statusBar).toContainText("🇮🇷");
    await expect(statusBar).toContainText("Sent: 1.00 MiB");
    await expect(statusBar).toContainText("Received: 2.00 MiB");
    await expect(page.getByText("unknown", { exact: true })).toHaveCount(0);

    await openHealth(page);
    const installButtons = page.getByRole("button", {
      name: "Install",
      exact: true,
    });
    await expect(installButtons).toHaveCount(2);
    await installButtons.nth(0).click();
    await expect(
      page.getByRole("button", { name: "Install", exact: true }),
    ).toHaveCount(1);
    await page.getByRole("button", { name: "Install", exact: true }).click();
    await expect(
      page.getByRole("button", { name: "Install", exact: true }),
    ).toHaveCount(0);

    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await expect(page.getByText("203.0.113.42")).toBeVisible();
    await expect(
      page.getByRole("img", {
        name: /traffic leaving this device and splitting/i,
      }),
    ).toBeVisible();
    await expect(page.locator(".traffic-flow-route")).toHaveCount(2);

    await page.getByRole("button", { name: "Pause" }).click();
    await expect(
      page.getByRole("heading", { name: "Paused", exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("button", { name: "Resume" })).toBeVisible();
    await expect(statusBar).toContainText("Internet connected");
    await expect(page.locator(".traffic-flow-route")).toHaveCount(0);
    await page.getByRole("button", { name: "Resume" }).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();

    await disconnectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Not connected" }),
    ).toBeVisible();
    await expect(page.locator(".traffic-flow-route")).toHaveCount(0);
    await expect(statusBar).toContainText("Internet connected");
    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await disconnectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Not connected" }),
    ).toBeVisible();
    await expect(statusBar).toContainText("Internet connected");
    await expect(page.locator(".traffic-flow-route")).toHaveCount(0);
    // A tray Stop may arrive after the page has already finished Disconnect.
    const repeatedStop = await page.evaluate(async () => {
      const modulePath = "/src/api/mock.ts";
      const { mockApi } = await import(modulePath);
      return mockApi.stop();
    });
    expect(repeatedStop.already_complete).toBe(true);
    await expect(
      page.getByRole("heading", { name: "Not connected" }),
    ).toBeVisible();
    await expect(statusBar).toContainText("Internet connected");
    await expect(page.locator(".traffic-flow-route")).toHaveCount(0);
  });

  test("adds a pasted site from Home and reroutes it in place", async ({
    page,
  }) => {
    await openFresh(page);
    await addSite(page, "https://www.aparat.com/v/abc", "Hiddify");
    await expect(page.getByTestId("toast")).toContainText(
      "www.aparat.com → Hiddify",
    );
    await expect(page.getByLabel("Site or IP")).toHaveValue("");
    const recent = page.getByRole("region", { name: "Your sites" });
    const row = recent
      .getByRole("listitem")
      .filter({ hasText: "www.aparat.com" });
    await expect(row.getByRole("combobox")).toHaveValue(
      "11111111-1111-1111-1111-111111111111",
    );
    await row.getByRole("combobox").selectOption("direct");
    await expect(row.getByRole("combobox")).toHaveValue("direct");
    await recent.getByRole("button", { name: /^All \d+/ }).click();
    await expect(page.getByRole("heading", { name: "Routing" })).toBeVisible();
    await expect(
      page.getByRole("cell", { name: "www.aparat.com", exact: true }),
    ).toBeVisible();
  });

  test("adds, reroutes and removes wildcard and regex site pins", async ({
    page,
  }) => {
    await openFresh(page);
    await addSite(page, "*.top", "DIRECT");
    const recent = page.getByRole("region", { name: "Your sites" });
    await expect(recent.getByText("*.top", { exact: true })).toBeVisible();
    const regex = "regex:^(?:api|cdn)\\d+\\.example\\.org$";
    await addSite(page, regex, "Hiddify");
    const row = recent.getByRole("listitem").filter({ hasText: regex });
    await row.getByRole("combobox").selectOption("direct");
    await expect(row.getByRole("combobox")).toHaveValue("direct");
    await goTo(page, "Routing", "Sites");
    for (const value of [regex, "*.top"]) {
      const cell = page.getByRole("cell", { name: value, exact: true });
      await expect(cell).toHaveCount(1);
      await expect(
        page.getByRole("button", { name: "Test route for " + value }),
      ).toHaveCount(0);
      await page
        .getByRole("button", { name: "Remove " + value, exact: true })
        .click();
      await expect(cell).toHaveCount(0);
    }
    await addSite(page, "regex:[", "DIRECT");
    await expect(page.getByLabel("Site or IP")).toHaveAttribute(
      "aria-invalid",
      "true",
    );
    await expect(page.getByLabel("Site or IP")).toHaveValue("regex:[");
  });

  test("adds a site from Basic mode without switching to Advanced", async ({
    page,
  }) => {
    await openFresh(page, "basic");
    await addSite(page, "digikala.com", "DIRECT");
    await expect(page.getByTestId("toast")).toContainText(
      "digikala.com → DIRECT",
    );
    await expect(nav(page, "Routing")).toHaveCount(0);
  });

  test("shows why Mihomo or TUN stopped instead of a bare error", async ({
    page,
  }) => {
    await openFresh(page);
    await installMissing(page);
    const detail =
      "platform operation failed: Mihomo exited immediately: wintun.dll was not found";
    await page.evaluate((reason) => {
      window.__BIFLOW_FAIL_NEXT_CONNECT?.(reason);
    }, detail);
    await connectButton(page).click();
    const failure = page.getByTestId("stack-failure");
    await expect(failure).toBeVisible();
    await expect(failure).toContainText("A connection step failed.");
    await expect(failure).toContainText("wintun.dll was not found");
    await expect(failure).not.toHaveText(/^error$/i);
  });

  test("disables lifecycle controls after the first Connect click", async ({
    page,
  }) => {
    await openFresh(page);
    await installMissing(page);
    const connect = page.locator("[data-connection-action='connect']");
    await expect(connect).toHaveAttribute("data-connect-glow", "available");
    await page.evaluate(() => {
      const seen: string[] = [];
      const record = () => {
        const label = document.querySelector(
          "[data-connection-action='connect'] .connection-action-label",
        );
        const text = label?.textContent?.trim();
        if (text && seen.at(-1) !== text) {
          seen.push(text);
        }
      };
      record();
      const observer = new MutationObserver(record);
      observer.observe(document.body, {
        subtree: true,
        childList: true,
        characterData: true,
      });
      window.__BIFLOW_STAGE_SEEN = seen;
      window.__BIFLOW_STAGE_STOP = () => observer.disconnect();
    });
    await connect.click();
    await expect(connect).toBeDisabled();
    await expect(connect).toHaveAttribute("data-processing", "true");
    await expect(connect).toHaveAttribute("data-connect-glow", "off");
    await connect.click({ force: true });
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("button", { name: "Pause" })).toBeEnabled();
    await expect(disconnectButton(page)).toBeEnabled();
    const stages = await page.evaluate(() => {
      window.__BIFLOW_STAGE_STOP?.();
      return window.__BIFLOW_STAGE_SEEN ?? [];
    });
    expect(stages).toEqual(
      expect.arrayContaining(["Start client", "Start Mihomo"]),
    );
  });

  test("connect installs missing apps before starting the stack", async ({
    page,
  }) => {
    await openFresh(page);
    await openHealth(page);
    await expect(
      page.getByRole("button", { name: "Install", exact: true }),
    ).toHaveCount(2);
    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Install", exact: true }),
    ).toHaveCount(0);
  });

  test("installs a missing helper from the advanced dashboard", async ({
    page,
  }) => {
    await openFresh(page);
    await page.evaluate(() => {
      sessionStorage.setItem("biflow-mock-force-missing-helper", "1");
      window.__BIFLOW_RESET_MOCK?.();
    });
    await page.reload();
    await expect(page.getByText("BiFlow")).toBeVisible();
    await expect(
      page.getByRole("heading", { name: "Needs attention" }),
    ).toBeVisible();
    await expect(
      page.getByText("Helper service is not installed or running"),
    ).toBeVisible();
    const installButtons = page.getByRole("button", {
      name: "Install",
      exact: true,
    });
    await expect(installButtons).toHaveCount(3);
    await installButtons.first().click();
    await expect(page.getByText("Mock helper is ready")).toBeVisible();
    await expect(installButtons).toHaveCount(2);
  });

  test("shows cloud rule counts and adds a custom direct rule", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Routing", "Iran rules");
    await expect(page.getByRole("heading", { name: "Routing" })).toBeVisible();
    await expect(
      page.getByText("62,828").or(page.getByText("62828")),
    ).toBeVisible();
    await expect(
      page.getByText("2,906").or(page.getByText("2906")),
    ).toBeVisible();

    await page.getByRole("button", { name: "Update from cloud" }).click();
    await expect(
      page.getByText("63,104").or(page.getByText("63104")),
    ).toBeVisible();

    await page.getByRole("tab", { name: "Sites", exact: true }).click();
    await addSite(page, "aparat.com", "DIRECT");
    await expect(
      page.getByRole("cell", { name: "aparat.com", exact: true }),
    ).toBeVisible();
  });

  test("routes a running application through a selected client", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Routing", "Apps");
    const route = page.getByRole("combobox", {
      name: "Route for kubectl.exe",
    });
    await expect(route).toBeVisible();
    await expect(page.getByTestId("application-routes")).toBeVisible();
    await route.selectOption({ label: "Hiddify" });
    await expect(route).toHaveValue("11111111-1111-1111-1111-111111111111");
    await expect(
      page.getByText("1 running", { exact: true }).first(),
    ).toBeVisible();
  });

  test("diagnoses whether a host is direct or vpn", async ({ page }) => {
    await openFresh(page);
    await goTo(page, "Troubleshoot", "Test");
    await page.getByLabel("Test IP or domain").fill("openai.com");
    await page.getByRole("button", { name: "Test flow" }).click();
    await expect(page.getByText("openai.com → Hiddify")).toBeVisible();

    await page.getByLabel("Test IP or domain").fill("example.ir");
    await page.getByRole("button", { name: "Test flow" }).click();
    await expect(page.getByText("example.ir → DIRECT")).toBeVisible();

    // Reachability probes the fixed domains; disconnected mock keeps the VPN
    // pair red and iran.ir green, and a red row explains its likely causes.
    const reachability = page.getByTestId("reachability");
    await expect(
      reachability.getByRole("heading", { name: "Reachability", exact: true }),
    ).toBeVisible();
    await expect(reachability.getByText("google.com")).toBeVisible();
    await expect(reachability.getByText("facebook.com")).toBeVisible();
    await expect(reachability.getByText("iran.ir")).toBeVisible();
    // "Unreachable" contains "Reachable", so the green label needs exact.
    await expect(
      reachability.getByText("Reachable", { exact: true }),
    ).toBeVisible();
    await reachability.getByText("google.com").click();
    await expect(page.getByRole("dialog")).toContainText("Press Connect first");
    await page.getByRole("button", { name: "Close" }).click();

    await page.getByRole("tab", { name: "Tools", exact: true }).click();
    await expect(
      page.getByRole("heading", { name: "Permanent debug.log", exact: true }),
    ).toBeVisible();
    await expect(page.getByTestId("debug-log-size")).toBeVisible();
    await page.getByRole("button", { name: "Show file" }).click();
    await expect(
      page.getByText("Opened the folder containing debug.log."),
    ).toBeVisible();
    page.once("dialog", (dialog) => dialog.accept());
    await page.getByRole("button", { name: "Delete log" }).click();
    await expect(
      page.getByText(/previous log content was deleted/i),
    ).toBeVisible();
    await expect(page.getByTestId("debug-log-size")).toHaveText("512 B");
    await page.getByRole("button", { name: "Export" }).click();
    await expect(page.getByText(/Included:.*debug\.log/)).toBeVisible();
  });

  test("saves a DIRECT DNS preset from Settings", async ({ page }) => {
    await openFresh(page);
    await goTo(page, "Settings", "Network");
    const dns = page.getByLabel("DIRECT DNS");
    await expect(dns).toHaveValue("fake_ip");
    await dns.selectOption("mokhaberat");
    await page.getByRole("button", { name: "Save settings" }).click();
    await expect(
      page.getByRole("button", { name: "Save settings" }),
    ).toBeDisabled();
    await expect(dns).toHaveValue("mokhaberat");
  });

  test("rings the window green while connected and amber while paused", async ({
    page,
  }) => {
    await openFresh(page);
    const shell = page.locator("[data-connection-glow]");
    await expect(shell).toHaveAttribute("data-connection-glow", "none");

    await openHealth(page);
    const installButtons = page.getByRole("button", {
      name: "Install",
      exact: true,
    });
    await expect(installButtons).toHaveCount(2);
    await installButtons.nth(0).click();
    await expect(installButtons).toHaveCount(1);
    await installButtons.first().click();
    await expect(installButtons).toHaveCount(0);

    await connectButton(page).click();
    await expect(shell).toHaveAttribute("data-connection-glow", "active");
    await expect(shell).toHaveClass(/connection-glow-active/);

    await page.getByRole("button", { name: "Pause" }).click();
    await expect(shell).toHaveAttribute("data-connection-glow", "paused");
    await expect(shell).toHaveClass(/connection-glow-paused/);

    await page.getByRole("button", { name: "Resume" }).click();
    await expect(shell).toHaveAttribute("data-connection-glow", "active");

    await disconnectButton(page).click();
    await expect(shell).toHaveAttribute("data-connection-glow", "none");
    await expect(shell).not.toHaveClass(/connection-glow\b/);
  });

  test("pins an Iran host onto Hiddify and back to direct", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Troubleshoot", "Test");
    await page.getByLabel("Test IP or domain").fill("https://www.example.ir/");
    await page.getByRole("button", { name: "Test flow" }).click();
    // The bundled Iran list keeps every .ir host direct until it is pinned.
    const flow = page.locator('[role="status"]').filter({
      hasText: "www.example.ir",
    });
    await expect(flow.getByText("www.example.ir → DIRECT")).toBeVisible();

    await flow.locator("select").selectOption({ label: "Hiddify" });
    await expect(flow.getByText("www.example.ir → Hiddify")).toBeVisible();

    await goTo(page, "Routing", "Sites");
    // Pins stay exactly as typed; the moved host keeps its www label.
    const pinned = page.getByRole("row").filter({
      has: page.getByText("www.example.ir", { exact: true }),
    });
    await expect(pinned.locator("select")).toHaveValue(
      "11111111-1111-1111-1111-111111111111",
    );

    await pinned.locator("select").selectOption("direct");
    await expect(pinned.locator("select")).toHaveValue("direct");
    await goTo(page, "Troubleshoot");
    await page.getByLabel("Test IP or domain").fill("www.example.ir");
    await page.getByRole("button", { name: "Test flow" }).click();
    await expect(page.getByText("www.example.ir → DIRECT")).toBeVisible();
  });

  test("restarts Hiddify on clean state from diagnostics", async ({ page }) => {
    await openFresh(page);
    await goTo(page, "Troubleshoot", "Tools");
    await expect(
      page.getByRole("heading", { name: "Fresh Hiddify start", exact: true }),
    ).toBeVisible();

    page.once("dialog", (dialog) => dialog.dismiss());
    await page.getByRole("button", { name: "Fresh Hiddify start" }).click();
    await expect(
      page.getByText(/Hiddify restarted on clean runtime state/),
    ).toHaveCount(0);

    page.once("dialog", (dialog) => dialog.accept());
    await page.getByRole("button", { name: "Fresh Hiddify start" }).click();
    await expect(
      page.getByText(/Hiddify restarted on clean runtime state/),
    ).toBeVisible();
    await expect(page.getByText(/Kept: db\.sqlite/)).toBeVisible();
    await expect(page.getByText(/Backup: .*hiddify-/)).toBeVisible();
  });

  test("explains when a side-tunnel adapter cannot deliver packets", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Troubleshoot", "Tools");
    await page.getByRole("button", { name: "Test tunnel egress" }).click();
    await expect(page.getByText(/on-link gateway 0\.0\.0\.0/)).toBeVisible();
  });

  test("adds a catalog client, pins a host, and sets MATCH Direct", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Clients");
    await page.getByRole("button", { name: "Add client" }).click();
    await expect(page.getByTestId("client-catalog")).toBeVisible();
    await page.getByRole("button", { name: /v2rayN/ }).click();
    await expect(page.getByTestId("client-card-v2rayn")).toBeVisible();
    const card = page.getByTestId("client-card-v2rayn");
    await card.getByText("Settings & pinned hosts").click();
    await card.getByPlaceholder("example.com").fill("openai.com");
    await card.getByRole("button", { name: "Pin" }).click();
    await expect(card.getByText("openai.com")).toBeVisible();
    // Where unmatched traffic goes is chosen on Home, next to Connect.
    await goTo(page, "Home");
    await page.getByTestId("default-route").selectOption("direct");
    await goTo(page, "Clients");
    await card.getByText("Settings & pinned hosts").click();
    await card.getByRole("button", { name: "Delete" }).click();
    const confirm = card.getByRole("dialog");
    await expect(confirm).toContainText(
      "Delete v2rayN? This affects 1 pinned hosts.",
    );
    await expect(confirm.getByText("Move pins to")).toBeVisible();
    await confirm.locator("select").selectOption({ label: "Hiddify" });
    await confirm.getByRole("button", { name: "Delete" }).click();
    await expect(page.getByTestId("client-card-v2rayn")).toHaveCount(0);

    await goTo(page, "Home");
    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
  });

  test("shows the live unmatched outbound and a read-only Mihomo config", async ({
    page,
  }) => {
    await openFresh(page);
    await connectButton(page).click();
    await expect(page.getByTestId("live-match")).toContainText("Hiddify");
    await openHealth(page);
    await page.getByRole("button", { name: /View config/ }).click();
    const config = page.getByTestId("mihomo-config");
    await expect(config).toBeVisible();
    await expect(config).toHaveAttribute("aria-readonly", "true");
    await expect(config).toContainText(
      "MATCH,client-11111111-1111-1111-1111-111111111111",
    );
    await expect(config.locator("textarea, input")).toHaveCount(0);
  });

  for (const [platform, navigatorPlatform, url, happAsset] of [
    [
      "macOS",
      "MacIntel",
      "https://formulae.brew.sh/formula/openvpn",
      "Happ.macOS.universal.dmg",
    ],
    [
      "Linux",
      "Linux x86_64",
      "https://openvpn.net/community-docs/installing-openvpn/",
      "Happ.linux.x64.deb",
    ],
    [
      "Windows",
      "Win32",
      "https://openvpn.net/community/",
      "setup-Happ.x64.exe",
    ],
  ] as const) {
    test(`opens the ${platform} OpenVPN and Happ downloads from Clients`, async ({
      page,
    }) => {
      await page.addInitScript((value) => {
        Object.defineProperty(navigator, "platform", { value });
      }, navigatorPlatform);
      await openFresh(page);
      await page.evaluate(async () => {
        // Intercept the mock desktop handoff without opening a real browser tab.
        const modulePath = "/src/api/desktop.ts";
        const { desktop } = await import(modulePath);
        desktop.openUrl = async (url: string) => {
          sessionStorage.setItem("client-download-test-url", url);
        };
      });
      await goTo(page, "Clients");
      await page.getByRole("button", { name: "Add client" }).click();
      const row = page.getByTestId("client-catalog-openvpn");
      const openedUrl = () =>
        page.evaluate(() => sessionStorage.getItem("client-download-test-url"));
      await row.getByRole("button", { name: "Download OpenVPN" }).click();
      await expect.poll(openedUrl).toBe(url);

      await row.getByRole("button", { name: /^OpenVPN/ }).click();
      const card = page.getByTestId("client-card-openvpn");
      await expect(
        card.getByText(
          platform === "macOS"
            ? "OpenVPN CLI was not found."
            : "OpenVPN is not installed on this system.",
        ),
      ).toBeVisible();
      await page.evaluate(() =>
        sessionStorage.removeItem("client-download-test-url"),
      );
      await card.getByRole("button", { name: "Download OpenVPN" }).click();
      await expect.poll(openedUrl).toBe(url);
      if (platform === "macOS") {
        await page.evaluate(() => {
          sessionStorage.setItem("biflow-mock-openvpn-installed", "1");
          window.dispatchEvent(new Event("focus"));
        });
        await expect(card.getByText("OpenVPN CLI is installed.")).toBeVisible();
        await expect(
          card.getByText("BiFlow side tunnels are unavailable on macOS."),
        ).toBeVisible();
        await expect(card.getByText("OpenVPN CLI was not found.")).toHaveCount(
          0,
        );
      }

      await page.getByRole("button", { name: "Add client" }).click();
      const happRow = page.getByTestId("client-catalog-happ");
      const happUrl = `https://github.com/Happ-proxy/happ-desktop/releases/latest/download/${happAsset}`;
      await happRow.getByRole("button", { name: "Download & install" }).click();
      await expect.poll(openedUrl).toBe(happUrl);
      await happRow.getByRole("button", { name: /^Happ/ }).click();
      const happCard = page.getByTestId("client-card-happ");
      await happCard.getByText("Settings & pinned hosts").click();
      await page.evaluate(() =>
        sessionStorage.removeItem("client-download-test-url"),
      );
      await happCard
        .getByRole("button", { name: "Download & install" })
        .click();
      await expect.poll(openedUrl).toBe(happUrl);
    });
  }

  test("picks a config file for OpenVPN and Windscribe", async ({ page }) => {
    await openFresh(page);
    await goTo(page, "Clients");
    await page.getByRole("button", { name: "Add client" }).click();
    await page
      .getByTestId("client-catalog")
      .getByRole("button", { name: /^OpenVPN/ })
      .click();
    const openvpn = page.getByTestId("client-card-openvpn");
    await openvpn.getByText("Settings & pinned hosts").click();
    await expect(openvpn.getByText("No file chosen")).toBeVisible();
    await expect(
      openvpn.locator("input[placeholder='profile.ovpn']"),
    ).toHaveCount(0);
    await openvpn.getByRole("button", { name: "Choose file" }).click();
    await expect(openvpn.getByText("biflow-mock-profile.ovpn")).toBeVisible();

    await page.getByRole("button", { name: "Add client" }).click();
    const windscribeRow = page.getByTestId("client-catalog-windscribe");
    await expect(
      windscribeRow.getByRole("button", { name: "Download OpenVPN" }),
    ).toBeVisible();
    await expect(
      windscribeRow.getByRole("button", { name: "Get Windscribe config" }),
    ).toBeVisible();
    await windscribeRow.getByRole("button", { name: /^Windscribe/ }).click();
    const windscribe = page.getByTestId("client-card-windscribe");
    await expect(
      windscribe.getByRole("button", { name: "Connect", exact: true }),
    ).toBeVisible();
    await expect(
      windscribe.getByRole("button", { name: "Disconnect", exact: true }),
    ).toBeVisible();
    await windscribe.getByText("Settings & pinned hosts").click();
    await expect(windscribe.getByText("No file chosen")).toBeVisible();
    await windscribe.getByRole("button", { name: "Choose file" }).click();
    await expect(
      windscribe.getByText("biflow-mock-profile.ovpn"),
    ).toBeVisible();
  });

  test("offers restart Mihomo or revert after a live settings change", async ({
    page,
  }) => {
    await openFresh(page);
    await installMissing(page);
    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();

    await page.getByTestId("default-route").selectOption("direct");
    const banner = page.getByTestId("settings-apply-banner");
    await expect(banner).toBeVisible();
    await expect(banner).toContainText(
      "Restart Mihomo to apply these settings",
    );
    await banner.getByRole("button", { name: "Revert changes" }).click();
    await expect(banner).toHaveCount(0);
    await expect(page.getByTestId("default-route")).not.toHaveValue("direct");

    await page.getByTestId("default-route").selectOption("direct");
    await expect(banner).toBeVisible();
    await banner.getByRole("button", { name: "Restart Mihomo" }).click();
    await expect(banner).toHaveCount(0);
    await expect(page.getByTestId("default-route")).toHaveValue("direct");
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
  });

  test("keeps the fixed viewport free of document overflow in English and Persian", async ({
    page,
  }) => {
    await openFresh(page);
    await walkAdvancedPages(page, [
      "Home",
      "Routing",
      "Clients",
      "Troubleshoot",
      "Settings",
    ]);

    await page.evaluate(() => {
      localStorage.setItem("biflow-language", "fa");
    });
    await page.reload();
    await expect(page.getByText("BiFlow")).toBeVisible();
    await walkAdvancedPages(page, [
      "خانه",
      "مسیرها",
      "کلاینت‌ها",
      "عیب‌یابی",
      "تنظیمات",
    ]);
  });

  test("starts in Basic mode on first launch and can return to Advanced", async ({
    page,
  }) => {
    await openFresh(page, "basic");
    await expect(connectButton(page)).toBeVisible();
    await expect(nav(page, "Routing")).toHaveCount(0);
    await expectNoDocumentOverflow(page);

    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await disconnectButton(page).click();

    await page.getByRole("radio", { name: "Advanced" }).click();
    await expect(
      page.getByRole("heading", { name: "Not connected" }),
    ).toBeVisible();
    await expect(nav(page, "Routing")).toBeVisible();
  });

  test("hides advanced chrome in Basic mode and can return to Advanced", async ({
    page,
  }) => {
    await openFresh(page);
    await page.getByRole("radio", { name: "Basic" }).click();
    await expect(connectButton(page)).toBeVisible();
    await expect(nav(page, "Routing")).toHaveCount(0);
    await expectNoDocumentOverflow(page);

    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Pause" }).click();
    await expect(
      page.getByRole("heading", { name: "Paused", exact: true }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Resume" }).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await disconnectButton(page).click();
    await expect(connectButton(page)).toBeVisible();

    await page.getByRole("radio", { name: "Advanced" }).click();
    await expect(
      page.getByRole("heading", { name: "Not connected" }),
    ).toBeVisible();
    await expect(nav(page, "Routing")).toBeVisible();
  });

  test("offers select all, copy, cut, and paste on text inputs", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Troubleshoot", "Test");
    const field = page.getByLabel("Test IP or domain");
    await field.fill("example.ir");
    await field.evaluate((node) => {
      if (node instanceof HTMLInputElement) {
        node.focus();
        node.setSelectionRange(0, 0);
      }
    });
    await field.click({ button: "right" });
    const menu = page.getByTestId("input-context-menu");
    await expect(menu).toBeVisible();
    await expect(
      menu.getByRole("menuitem", { name: "Select All" }),
    ).toBeEnabled();
    await expect(menu.getByRole("menuitem", { name: "Copy" })).toBeDisabled();
    await expect(menu.getByRole("menuitem", { name: "Cut" })).toBeDisabled();
    await expect(menu.getByRole("menuitem", { name: "Paste" })).toBeEnabled();
    await menu.getByRole("menuitem", { name: "Select All" }).click();
    await expect(field).toHaveJSProperty("selectionStart", 0);
    await expect(field).toHaveJSProperty("selectionEnd", "example.ir".length);
    await field.click({ button: "right" });
    await expect(page.getByRole("menuitem", { name: "Copy" })).toBeEnabled();
    await expect(page.getByRole("menuitem", { name: "Cut" })).toBeEnabled();
  });

  test("pastes clipboard text into controlled diagnostics and direct-rule fields", async ({
    page,
    context,
  }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await openFresh(page);
    await page.evaluate(() =>
      navigator.clipboard.writeText("pasted.example.ir"),
    );

    await goTo(page, "Troubleshoot", "Test");
    const diagnosticsField = page.getByLabel("Test IP or domain");
    await diagnosticsField.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Paste" }).click();
    await expect(diagnosticsField).toHaveValue("pasted.example.ir");

    await page.evaluate(() => navigator.clipboard.writeText("kavenegar.com"));
    await goTo(page, "Routing", "Sites");
    const ruleField = page.getByLabel("Site or IP");
    await ruleField.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Paste" }).click();
    await expect(ruleField).toHaveValue("kavenegar.com");
  });

  test("lists live DIRECT and VPN connections after connect", async ({
    page,
  }) => {
    await openFresh(page);
    await connectButton(page).click();
    await expect(
      page.getByRole("heading", { name: "Connected", exact: true }),
    ).toBeVisible();
    await goTo(page, "Troubleshoot", "Live");
    const card = page.getByTestId("live-connections");
    await expect(card).toBeVisible();
    // The actions column is an outbound <select> that also lists DIRECT, so
    // assert the route badge span rather than every cell named DIRECT.
    const directRow = card.getByRole("row").filter({
      has: page.getByText("digikala.ir"),
    });
    await expect(
      directRow.locator("span", { hasText: "DIRECT" }),
    ).toBeVisible();
    const vpnRow = card.getByRole("row").filter({
      has: page.getByText("openai.com"),
    });
    await expect(vpnRow.locator("span", { hasText: "Hiddify" })).toBeVisible();
  });

  test("blocks the document context menu", async ({ page }) => {
    await openFresh(page);
    const prevented = await page.evaluate(() => {
      const event = new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
      });
      document.dispatchEvent(event);
      return event.defaultPrevented;
    });
    expect(prevented).toBe(true);
  });

  test("shows About developers, version, and update check", async ({
    page,
  }) => {
    await openFresh(page);
    await goTo(page, "Settings", "About");
    await expect(page.getByText("Developers", { exact: true })).toBeVisible();
    await expect(
      page.getByText("Dariush Vesal · Omis Asgari · Reza Mahdavi", {
        exact: true,
      }),
    ).toBeVisible();
    await expect(page.getByText(/Version \d+\.\d+\.\d+/)).toBeVisible();
    await page.getByRole("button", { name: "Check for updates" }).click();
    await expect(page.getByText(/latest published version/i)).toBeVisible();
    await expectNoDocumentOverflow(page);

    await page.evaluate(() =>
      sessionStorage.setItem("biflow-mock-update-available", "1"),
    );
    await page.getByRole("button", { name: "Check for updates" }).click();
    await expect(page.getByText(/Version 9\.9\.9 is available/i)).toBeVisible();
    await page
      .getByRole("button", { name: /(?:Install update|Download) 9\.9\.9/i })
      .click();
    await expect(page.getByRole("progressbar")).toBeVisible();
    await expect(
      page.getByText("an update is already in progress"),
    ).toHaveCount(0);
  });

  test("installs and restarts the macOS update while preserving paused intent", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "platform", { get: () => "MacIntel" });
    });
    await openFresh(page);
    await connectButton(page).click();
    const pause = page.locator("[data-connection-action='pause']");
    await expect(pause).toBeEnabled();
    await pause.click();
    await expect(
      page.getByRole("heading", { name: "Paused", exact: true }),
    ).toBeVisible();
    await goTo(page, "Settings", "About");
    await page.evaluate(() =>
      sessionStorage.setItem("biflow-mock-update-available", "1"),
    );
    await page.getByRole("button", { name: "Check for updates" }).click();
    await page.getByRole("button", { name: "Install update 9.9.9" }).click();
    await expect(
      page
        .getByRole("region", { name: "About", exact: true })
        .getByRole("status"),
    ).toContainText("Restarting BiFlow");
    await expect(
      page.getByRole("button", { name: "Check for updates" }),
    ).toBeDisabled();
    await goTo(page, "Home");
    await expect(
      page.getByRole("heading", { name: "Paused", exact: true }),
    ).toBeVisible();
  });

  test("keeps a subdomain pin exact while connected", async ({ page }) => {
    await openFresh(page);
    await goTo(page, "Routing", "Sites");
    await addSite(page, "api.shop.example.com", "DIRECT");
    await expect(
      page.getByRole("cell", { name: "api.shop.example.com", exact: true }),
    ).toBeVisible();

    await goTo(page, "Troubleshoot", "Test");
    await page.getByLabel("Test IP or domain").fill("www.technolife.com");
    await page.getByRole("button", { name: "Test flow" }).click();
    await expect(page.getByText("www.technolife.com → DIRECT")).toBeVisible();
  });
});
