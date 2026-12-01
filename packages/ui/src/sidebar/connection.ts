/**
 * How a source's connection looks: a tone (color) and a shape, so the state never rests on color
 * alone, in the language of the session status dots (solid, ring, hollow).
 */
export type SourceTone = 'connected' | 'attention' | 'off';
export type SourceShape = 'solid' | 'ring-dot' | 'ring' | 'dash';
