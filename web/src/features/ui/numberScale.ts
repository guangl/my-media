function decimals(value: number) {
  const [base, exponent = "0"] = String(value).split("e");
  return Math.max(0, (base.split(".")[1]?.length ?? 0) - Number(exponent));
}

// HTML steps are anchored at min. Round away binary noise before checking
// whole ticks, so a range from 0 to 0.3 in steps of 0.1 includes its endpoint.
export function numberScale(min: number, max: number, step: number) {
  const increment = step > 0 && Number.isFinite(step) ? step : 1;
  const precision = Math.min(100, Math.max(decimals(min), decimals(increment)));
  const ticks = (value: number) => Number(((value - min) / increment).toPrecision(15));
  const lastIndex = Math.max(0, Math.floor(ticks(max)));
  const at = (index: number) => Number((min + index * increment).toFixed(precision));
  return {
    increment,
    precision,
    last: at(lastIndex),
    snap(value: number) {
      const target = Number.isFinite(value) ? value : (min + max) / 2;
      return at(Math.max(0, Math.min(lastIndex, Math.round(ticks(target)))));
    },
  };
}
