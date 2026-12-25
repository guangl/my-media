// Keep HTTP status and non-JSON bodies available for downloads and conflict handling.
type Options = Pick<RequestInit, "cache" | "signal" | "redirect">;

export function getResponse(path: string, options: Options = {}) {
  return fetch(path, options);
}

export function postJson(path: string, body: unknown, options: Options = {}) {
  return fetch(path, {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

export async function readJson<T>(path: string, options?: Options): Promise<T> {
  const response = await getResponse(path, options);
  if (!response.ok) throw new Error();
  return response.json();
}
