/**
 * Reduces anything a user might paste to the host a routing rule matches on.
 *
 * The rule parser rejects URLs, so `https://www.example.ir/` has to become
 * `www.example.ir` before it reaches the backend. Everything that is not a host —
 * scheme, credentials, port, path, query, fragment — is dropped.
 */
export function extractHost(input: string): string {
  let value = input.trim();
  if (value === "") return "";

  // Strip the scheme, or a protocol-relative `//host` prefix.
  value = value.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").replace(/^\/\//, "");
  // Anything after the authority is not part of the host.
  value = value.split(/[/?#\\]/, 1)[0] ?? "";
  // user:password@host
  const at = value.lastIndexOf("@");
  if (at !== -1) value = value.slice(at + 1);

  if (value.startsWith("[")) {
    // Bracketed IPv6 keeps its colons; the port lives outside the bracket.
    const close = value.indexOf("]");
    if (close !== -1) return value.slice(1, close).toLowerCase();
  }
  // A bare IPv6 address has several colons and no port to strip.
  if ((value.match(/:/g) ?? []).length <= 1) {
    value = value.split(":", 1)[0] ?? "";
  }

  // A trailing dot is a valid FQDN root but never matches a rule.
  return value.replace(/\.+$/, "").toLowerCase();
}

/** Only pin inputs accept patterns. Diagnostics still needs a concrete host. */
export function siteInput(input: string): string {
  const value = input.trim();
  if (/^regex:/i.test(value)) return "regex:" + value.slice(6).trim();
  if (value.startsWith("/") && !value.startsWith("//")) {
    const literal = /^\/(.+)\/i?$/.exec(value);
    return literal ? "regex:" + literal[1] : "";
  }
  if (
    value.startsWith("^") ||
    value.startsWith("(?i)") ||
    (!/[/?#@]/.test(value) && (value.endsWith("$") || value.includes("\\.")))
  ) {
    return "regex:" + value;
  }
  return extractHost(value);
}

// Mirror SitePattern before trying a regex in the mock or the webview.
function repeatsComplexGroup(source: string): boolean {
  const groups: boolean[] = [];
  let inClass = false;
  for (let i = 0; i < source.length; i++) {
    const ch = source.charAt(i);
    if (ch === "\\") {
      i++;
      continue;
    }
    if (ch === "[") inClass = true;
    if (ch === "]") inClass = false;
    if (inClass) continue;
    if (ch === "(") groups.push(false);
    if (ch === ")" && groups.pop() && /[*+{]/.test(source.charAt(i + 1)))
      return true;
    if (ch === "?" && source[i + 1] === ":") continue;
    if (groups.length && /[)*+?{|]/.test(ch)) groups[groups.length - 1] = true;
  }
  return false;
}

export function validSiteInput(value: string): boolean {
  if (!value) return false;
  if (value.startsWith("regex:")) {
    const source = value.slice(6).replace(/^\(\?i\)/, "");
    if (
      source.length > 512 ||
      /[^!-~]|[/@#]|\(\?(?!:)|&&|~~|--|\[\[|\\(?:[xu]\{|[pP])/.test(source) ||
      source.replace(/\{\d+,\d*\}/g, "").includes(",") ||
      repeatsComplexGroup(source)
    )
      return false;
    try {
      return !new RegExp(source, "iu").test("");
    } catch {
      return false;
    }
  }
  if (!value.includes("*")) return true;
  if (
    !value.startsWith("*.") ||
    !/^[\p{L}\p{N}\p{M}.-]+$/u.test(value.slice(2))
  )
    return false;
  try {
    const host = new URL("https://x." + value.slice(2)).hostname;
    return (
      host.length <= 253 &&
      host
        .split(".")
        .every(
          (label) =>
            /^[a-z0-9-]{1,63}$/.test(label) &&
            !label.startsWith("-") &&
            !label.endsWith("-"),
        )
    );
  } catch {
    return false;
  }
}
