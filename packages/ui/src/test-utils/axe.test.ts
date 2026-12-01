import { describe, expect, it } from 'vitest';

import { axeViolations } from './axe';

describe('axeViolations', () => {
  it('reports violations under happy-dom, in both themes', async () => {
    const element = document.createElement('div');
    element.innerHTML = '<span role="img"></span>';
    document.body.append(element);
    try {
      const found = await axeViolations(element);
      expect(found).toHaveLength(2);
      expect(found[0]).toMatch(/^\[light\] role-img-alt:/);
      expect(found[1]).toMatch(/^\[dark\] role-img-alt:/);
    } finally {
      element.remove();
    }
  });

  it('restores the theme it found', async () => {
    document.documentElement.dataset.theme = 'dark';
    try {
      await axeViolations(document.body);
      expect(document.documentElement.dataset.theme).toBe('dark');
    } finally {
      delete document.documentElement.dataset.theme;
    }
  });
});
