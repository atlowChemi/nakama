/** The schemes a rendered link may have (ADR 0003): everything else is shown as text. */
const ALLOWED = new Set(['http:', 'https:', 'mailto:']);

/**
 * `href` when a link may point there: an absolute URL, parsed on its own, whose scheme is
 * `http:`, `https:` or `mailto:`. Relative and protocol-relative URLs, and every other scheme
 * (`javascript:`, `data:`, `file:`, …), give null, and the link is drawn as plain text.
 */
export function allowedHref(href: string | null | undefined): string | null {
  if (!href) return null;
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return null;
  }
  return ALLOWED.has(url.protocol) ? url.href : null;
}
