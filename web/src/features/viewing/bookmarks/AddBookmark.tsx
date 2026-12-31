import { Button } from "@mantine/core";
import { BookmarkPlus, Check } from "lucide-react";
import { useState } from "react";
import { newId } from "../../common/id";
import { BookmarkDialog } from "./BookmarkDialog";
import { newMark } from "./model";
import type { Mark } from "./model";

export function AddBookmark({
  itemId,
  title,
  position,
}: {
  itemId: string;
  title: string;
  position: number;
}) {
  const [mark, setMark] = useState<Mark>();
  const [saved, setSaved] = useState(false);
  const Icon = saved ? Check : BookmarkPlus;
  return (
    <>
      <Button
        type="button"
        variant="subtle"
        disabled={!itemId}
        leftSection={<Icon size={16} aria-hidden />}
        onClick={() => setMark(newMark(newId(), itemId, title, position))}
      >
        {saved ? "已添加书签" : "添加书签"}
      </Button>
      {mark && (
        <BookmarkDialog
          mark={mark}
          onClose={(success) => {
            setSaved(success);
            setMark(undefined);
          }}
        />
      )}
    </>
  );
}
