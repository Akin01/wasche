// Badge colors for contact groups: the group's chosen color, else one derived from its id.

/** Preset swatches offered by the color picker, also used for the automatic colors. */
export const GROUP_PALETTE: { name: string; value: string }[] = [
  { name: 'Green', value: '#00a884' },
  { name: 'Sky', value: '#53bdeb' },
  { name: 'Amber', value: '#ffbc38' },
  { name: 'Red', value: '#f15c6d' },
  { name: 'Violet', value: '#a78bfa' },
  { name: 'Mint', value: '#06cf9c' },
  { name: 'Orange', value: '#fb923c' },
  { name: 'Pink', value: '#f472b6' },
  { name: 'Blue', value: '#38bdf8' },
  { name: 'Yellow', value: '#facc15' }
];

/** The color a group gets when none is chosen. */
export function autoGroupColor(id: number): string {
  const idx = (Math.imul(id, 2654435761) >>> 0) % GROUP_PALETTE.length;
  return GROUP_PALETTE[idx].value;
}

export function groupColor(group: { id: number; color?: string | null }): string {
  return group.color || autoGroupColor(group.id);
}

/** Rough perceived brightness of `#rrggbb`, 0 (black) to 1 (white). */
function brightness(hex: string): number {
  const n = parseInt(hex.slice(1), 16);
  return (0.2126 * ((n >> 16) & 255) + 0.7152 * ((n >> 8) & 255) + 0.0722 * (n & 255)) / 255;
}

/**
 * Inline style for a group chip: tinted background, colored border and text. A dark custom
 * color would vanish as text on the dark UI, so it fills the chip and the text turns light.
 */
export function groupChipStyle(group: {
  id: number;
  color?: string | null;
}): Record<string, string> {
  const color = groupColor(group);
  if (brightness(color) < 0.35) {
    return {
      background: `${color}cc`,
      border: `1px solid color-mix(in srgb, ${color} 55%, var(--color-text-main))`,
      color: 'var(--color-text-main)'
    };
  }
  return {
    background: `${color}1f`,
    border: `1px solid ${color}66`,
    color
  };
}
