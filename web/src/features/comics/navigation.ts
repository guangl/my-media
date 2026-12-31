// Arrow keys follow the physical side of the page. PageUp and PageDown always
// follow the numbered sequence, even when a volume reads right to left.
export function pageForKey(key: string, index: number, total: number, rtl: boolean) {
  const step = rtl ? -1 : 1;
  switch (key) {
    case "Home":
      return 0;
    case "End":
      return total - 1;
    case "ArrowLeft":
      return index - step;
    case "ArrowRight":
      return index + step;
    case "PageUp":
      return index - 1;
    case "PageDown":
      return index + 1;
  }
}

export function swipeKey(dx: number, dy: number) {
  if (Math.abs(dx) < 48 || Math.abs(dx) < Math.abs(dy) * 1.5) return;
  return dx < 0 ? "ArrowRight" : "ArrowLeft";
}

export function pageFromInput(value: string, total: number) {
  const page = Number(value);
  if (/^\d+$/.test(value) && page >= 1 && page <= total) return page - 1;
}
