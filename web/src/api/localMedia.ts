import { z } from "zod";
import { getResponse, readJson } from "./management";

export const localMediaOptions = {
  queryKey: ["localMediaEnabled"],
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const result = await readJson<{ enabled: boolean }>("/api/local-media/capabilities", {
      signal,
      redirect: "error",
      cache: "no-store",
    });
    return result.enabled === true;
  },
};

export async function readChapter(url: string, signal: AbortSignal): Promise<string> {
  const response = await getResponse(url, { signal, cache: "no-store", redirect: "error" });
  if ([404, 409, 410].includes(response.status)) {
    throw new Error("章节已不可用，请检查文件或重新扫描后打开。");
  }
  if (response.status === 413) throw new Error("章节内容过大，无法读取。");
  if (response.status === 422) throw new Error("无法解析此章节，请检查文件格式或编码。");
  if (!response.ok || response.headers.get("Content-Type")?.split(";")[0].trim() !== "text/plain") {
    throw new Error("章节读取失败，请稍后重试。");
  }
  return response.text();
}

export type MediaIdentity = { id: string; revision: string };

export function localMediaPath({ id, revision }: MediaIdentity) {
  return "/api/local-media/" + encodeURIComponent(id) + "/" + encodeURIComponent(revision) + "/";
}

export const progressSchema = z.object({
  version: z.number().int().nonnegative(),
  index: z.number().int().nonnegative(),
  positionMs: z.number().int().nonnegative(),
  fraction: z.number().min(0).max(1),
});
export type Progress = z.infer<typeof progressSchema>;

export async function readProgress(item: MediaIdentity) {
  const data = await readJson<unknown>(localMediaPath(item) + "progress", {
    signal: AbortSignal.timeout(3000),
    cache: "no-store",
    redirect: "error",
  });
  return progressSchema.parse(data);
}

export async function writeProgress(item: MediaIdentity, value: Progress) {
  const response = await fetch(localMediaPath(item) + "progress", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(value),
    signal: AbortSignal.timeout(5000),
    keepalive: true,
    cache: "no-store",
    redirect: "error",
  });
  const conflict = response.status === 409;
  if (!response.ok && !conflict) throw new Error("进度同步失败");
  const current = progressSchema.parse(await response.json());
  if (!conflict && current.version <= value.version) throw new Error("进度版本未更新");
  return { conflict, current };
}
