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

/** Inline style for a group chip: tinted background, colored border and text. */
export function groupChipStyle(group: {
  id: number;
  color?: string | null;
}): Record<string, string> {
  const color = groupColor(group);
  return {
    background: `${color}1f`,
    border: `1px solid ${color}66`,
    color
  };
}
