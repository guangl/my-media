export function runtime(seconds: number) {
  if (!(seconds > 0 && Number.isFinite(seconds))) return "";
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, Math.floor(seconds) % 60]
    .map((value) => String(value).padStart(2, "0"))
    .join(":");
}

export function containerLabel(container: string, path: string) {
  const extension = path.match(/\.([^./]+)$/)?.[1];
  return (
    /^[\w-]+(?:,[\w-]+)+$/.test(container) && extension ? extension : container
  ).toUpperCase();
}

export function technicalSummary(text: string, path: string, seconds = 0) {
  return text
    .split("·")
    .map((value) => {
      const part = value.trim();
      const duration = part.match(/^(-?\d+(?:\.\d+)?|nan|inf)\s*(?:秒|s)$/i);
      if (duration) return runtime(seconds) || runtime(Number(duration[1]));
      return containerLabel(part, path);
    })
    .filter(Boolean)
    .join(" · ");
}
