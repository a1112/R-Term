// xterm passes the resolved selection/cursor colors to its glyph renderer.
// A plain RGB block can be drawn using that foreground and the existing background pass.
const QUADRANT_MASKS = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];

export function writeBlockVertices(
  vertices: Float32Array, offset: number, code: number, fg: number, bg: number,
  ext: number, width: number, cell: { width: number; height: number },
  canvas: { width: number; height: number },
): boolean {
  const quadrants = code >= 0x2596 && code <= 0x259f
    ? QUADRANT_MASKS[code - 0x2596]
    : code === 0x258c ? 5 : code === 0x2590 ? 10 : 0;
  if (code !== 0x2580 && code !== 0x2584 && code !== 0x2588 && !quadrants) return false;
  // The top byte contains both color mode and style flags. Decorated characters
  // retain the atlas path so that underlining, dim, inverse and extended styles work.
  if (width !== 1 || (fg >>> 24) !== 3 || (bg >>> 26) !== 0 || ext !== 0) return false;
  if (fg === bg) {
    // The background pass already fills this RGB cell. Zero size is also
    // essential when the slot held visible geometry on the preceding frame.
    vertices[offset + 2] = vertices[offset + 3] = 0;
    return true;
  }
  const split = Math.round(cell.height / 2);
  const top = code === 0x2584 ? split : 0;
  const bottom = code === 0x2580 ? split : cell.height;
  vertices[offset] = 0;
  vertices[offset + 1] = top;
  vertices[offset + 2] = cell.width / canvas.width;
  vertices[offset + 3] = (bottom - top) / canvas.height;
  // A negative texture-page index tags solid geometry and encodes the blue channel.
  // Reuse the UV fields for red and green, keeping the existing per-cell stride.
  vertices[offset + 4] = -1 - (fg & 255) - (quadrants << 8);
  vertices[offset + 5] = ((fg >>> 16) & 255) / 255;
  vertices[offset + 6] = ((fg >>> 8) & 255) / 255;
  vertices[offset + 7] = quadrants ? cell.width : 0;
  vertices[offset + 8] = quadrants ? cell.height : 0;
  return true;
}
