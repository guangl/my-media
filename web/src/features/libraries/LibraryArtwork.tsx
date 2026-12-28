import { getResponse } from "../../api/management";
import { useQuery } from "@tanstack/react-query";
import { Film, LockKeyhole } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Library } from "../../gen/mymedia/v1/system_pb";

const illustrations = new Set([
  "movie",
  "series",
  "anime",
  "documentary",
  "music",
  "novel",
  "comic",
]);

export function LibraryArtwork({ lib, preview }: { lib: Library; preview?: File | null }) {
  const privateShelf = lib.roots.some((root) => root.split("/").includes(".private-video"));
  const cover = useQuery({
    queryKey: ["libraryCover", lib.id],
    enabled: preview === undefined,
    queryFn: async ({ signal }) => {
      const res = await getResponse("/manage/cover/" + lib.id, { redirect: "manual", signal });
      return res.ok && res.headers.get("Content-Type")?.startsWith("image/") ? res.blob() : null;
    },
  });
  const blob = preview === undefined ? cover.data : preview;
  const [url, setUrl] = useState("");
  useEffect(() => {
    if (!blob || blob.size > 921600) {
      setUrl("");
      return;
    }
    const src = URL.createObjectURL(blob);
    setUrl(src);
    return () => URL.revokeObjectURL(src);
  }, [blob]);
  const art = useQuery({
    queryKey: ["libraryArt", lib.id, privateShelf],
    enabled: !privateShelf && blob === null,
    staleTime: 300000,
    queryFn: async ({ signal }) => {
      const { items } = await api.catalog(
        { libraryId: lib.id, skipStats: true, searchGroup: lib.kind === "movie" ? "" : "series" },
        { signal },
      );
      return [
        ...new Set(
          items
            .filter(
              (item) => item.provider !== "av" && !item.path.split("/").includes(".private-video"),
            )
            .map((item) => item.thumbnail)
            .filter((src) => src.startsWith("/images/")),
        ),
      ].slice(0, 3);
    },
  });
  const images = url ? [url] : privateShelf ? [] : (art.data ?? []);
  const Icon = privateShelf ? LockKeyhole : Film;
  const illustrated = !privateShelf && illustrations.has(lib.kind);
  return (
    <div className="shelfArt" data-private={privateShelf} aria-hidden>
      {images.length ? (
        images.map((src) => <img key={src} alt="" src={src} decoding="async" />)
      ) : illustrated ? (
        <img alt="" src={"/art/" + lib.kind + ".svg"} decoding="async" />
      ) : (
        <Icon size={38} strokeWidth={1.5} />
      )}
    </div>
  );
}
