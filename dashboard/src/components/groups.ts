// Deterministic badge colors for contact groups, keyed by group id.

const GROUP_PALETTE = [
  '#00a884',
  '#53bdeb',
  '#ffbc38',
  '#f15c6d',
  '#a78bfa',
  '#06cf9c',
  '#fb923c',
  '#f472b6',
  '#38bdf8',
  '#facc15'
];

export function groupColor(id: number): string {
  const idx = (Math.imul(id, 2654435761) >>> 0) % GROUP_PALETTE.length;
  return GROUP_PALETTE[idx];
}

/** Inline style for a group chip: tinted background, colored border and text. */
export function groupChipStyle(id: number): Record<string, string> {
  const color = groupColor(id);
  return {
    background: `${color}1f`,
    border: `1px solid ${color}66`,
    color
  };
}
