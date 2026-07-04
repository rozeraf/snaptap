function hue(index: number, total: number): number {
    return Math.round((index / Math.max(total, 1)) * 360);
}

export function pairColor(index: number, total: number): string {
    return `hsl(${hue(index, total)}, 65%, 58%)`;
}

// solid dark tinted background - clearly visible on dark theme
export function pairColorBg(index: number, total: number): string {
    return `hsl(${hue(index, total)}, 45%, 20%)`;
}
