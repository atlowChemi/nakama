/** Made-up images for the conversation components' stories (CNV-8), drawn on a canvas. */
import type { ImageTile } from './images';

/**
 * A made-up picture, drawn here: a window with a title bar and a few rows, `width` × `height`.
 * Returned as a PNG `data:` URL, as the app hands images over.
 */
export function picture(width: number, height: number, hue: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d');
  if (!context) return '';
  context.fillStyle = `hsl(${hue} 30% 92%)`;
  context.fillRect(0, 0, width, height);
  context.fillStyle = `hsl(${hue} 45% 45%)`;
  context.fillRect(0, 0, width, Math.round(height * 0.12));
  context.fillStyle = `hsl(${hue} 20% 70%)`;
  for (let row = 0; row < 5; row++) {
    const top = Math.round(height * (0.22 + row * 0.14));
    context.fillRect(Math.round(width * 0.08), top, Math.round(width * (0.84 - row * 0.1)), 8);
  }
  return canvas.toDataURL('image/png');
}

export function shown(key: string, label: string, src: string): ImageTile {
  return { key, label, src, state: 'shown', note: null };
}
