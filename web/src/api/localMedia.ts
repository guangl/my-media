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
