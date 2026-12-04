import { describe, expect, it } from 'vitest';

import { allowedHref } from './links';

describe('allowedHref', () => {
  it('allows absolute http, https and mailto URLs', () => {
    expect(allowedHref('https://example.com/a?b=c')).toBe('https://example.com/a?b=c');
    expect(allowedHref('http://example.com')).toBe('http://example.com/');
    expect(allowedHref('mailto:ops@example.com')).toBe('mailto:ops@example.com');
    expect(allowedHref('HTTPS://Example.com/x')).toBe('https://example.com/x');
  });

  it.each([
    'javascript:alert(1)',
    'JaVaScRiPt:alert(1)',
    ' javascript:alert(1)',
    'vbscript:msgbox(1)',
    'data:text/html;base64,PHNjcmlwdD4=',
    'data:image/png;base64,iVBORw0KGgo=',
    'file:///etc/passwd',
    'tauri://localhost/x',
    '/settings',
    '//evil.example.com/x',
    'example.com',
    '',
    null,
    undefined,
  ])('refuses %s', (href) => {
    expect(allowedHref(href)).toBeNull();
  });
});
