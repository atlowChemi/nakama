import { describe, expect, it } from 'vitest';

import { imagePosition, type ImageTile, stepImage, viewable } from './images';

function tile(key: string, state: ImageTile['state'] = 'shown'): ImageTile {
  return {
    key,
    label: `Image ${key}`,
    src: state === 'shown' ? `data:image/png;base64,${key}` : null,
    state,
    note: state === 'shown' || state === 'loading' ? null : 'Not shown',
  };
}

describe('viewable', () => {
  it('is only a shown image with its data', () => {
    expect(viewable(tile('a'))).toBe(true);
    expect(viewable(tile('a', 'loading'))).toBe(false);
    expect(viewable(tile('a', 'failed'))).toBe(false);
    expect(viewable(tile('a', 'not_shown'))).toBe(false);
    expect(viewable({ ...tile('a'), src: null })).toBe(false);
    expect(viewable(undefined)).toBe(false);
  });
});

describe('stepImage', () => {
  const images = [tile('a'), tile('b'), tile('c')];

  it('moves to the image before or after', () => {
    expect(stepImage(images, 0, 1)).toBe(1);
    expect(stepImage(images, 1, 1)).toBe(2);
    expect(stepImage(images, 2, -1)).toBe(1);
    expect(stepImage(images, 1, -1)).toBe(0);
  });

  it('stops at either end, never wrapping round', () => {
    expect(stepImage(images, 0, -1)).toBeNull();
    expect(stepImage(images, 2, 1)).toBeNull();
    expect(stepImage([tile('a')], 0, 1)).toBeNull();
    expect(stepImage([tile('a')], 0, -1)).toBeNull();
  });

  it('steps over images that do not show', () => {
    const mixed = [
      tile('a'),
      tile('b', 'loading'),
      tile('c', 'failed'),
      tile('d'),
      tile('e', 'not_shown'),
    ];
    expect(stepImage(mixed, 0, 1)).toBe(3);
    expect(stepImage(mixed, 3, -1)).toBe(0);
    expect(stepImage(mixed, 3, 1)).toBeNull();
  });
});

describe('imagePosition', () => {
  it('counts only the images that show', () => {
    const mixed = [tile('a', 'failed'), tile('b'), tile('c', 'loading'), tile('d')];
    expect(imagePosition(mixed, 1)).toEqual({ at: 1, of: 2 });
    expect(imagePosition(mixed, 3)).toEqual({ at: 2, of: 2 });
    expect(imagePosition([tile('a')], 0)).toEqual({ at: 1, of: 1 });
  });

  it('is null for an image that does not show, or is not there', () => {
    expect(imagePosition([tile('a', 'loading'), tile('b')], 0)).toBeNull();
    expect(imagePosition([tile('a')], 3)).toBeNull();
  });
});
