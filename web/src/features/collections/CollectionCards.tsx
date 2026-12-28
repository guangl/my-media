import { UnstyledButton } from "@mantine/core";
import { Layers } from "lucide-react";
import { localArtwork } from "../common/artwork";
import { Poster } from "../common/Poster";
import type { Collection } from "./model";

export function CollectionCards({
  groups,
  open,
}: {
  groups: Collection[];
  open: (id: string) => void;
}) {
  return groups.map((group) => {
    const src =
      localArtwork(group.poster) || localArtwork(group.items.find((f) => f.poster)?.poster ?? "");
    return (
      <div className="line media setCard" key={group.id}>
        <Poster
          src={src || "/art/movie.svg"}
          onError={(e) => {
            if (e.currentTarget.getAttribute("src") !== "/art/movie.svg")
              e.currentTarget.src = "/art/movie.svg";
          }}
        />
        <span className="setBadge">
          <Layers size={13} />
          合集
        </span>
        <UnstyledButton className="itemName" onClick={() => open(group.id)}>
          <span>{group.title}</span>
        </UnstyledButton>
        <small>
          已收录 {group.owned} 部 · 缺失 {group.missing} 部
        </small>
      </div>
    );
  });
}
