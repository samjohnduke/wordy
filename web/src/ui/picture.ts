import { useEffect, useState } from "react";
import type { Attachment } from "../doc/project";
import { useProjectStore, useSnapshot } from "./hooks";

const PICTURES = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif"];

export const isPicture = ({ mime }: Attachment) => PICTURES.includes(mime);

export type Picture = { state: "none" | "loading" } | { state: "ready"; url: string };

export function usePicture(attachment: Attachment | undefined): Picture {
  const store = useProjectStore();
  const path = attachment && isPicture(attachment) ? attachment.path : "";
  const mime = attachment?.mime ?? "";
  const available = useSnapshot((snapshot) => snapshot.room.assets.has(path));
  const [picture, setPicture] = useState<Picture>({ state: "none" });

  useEffect(() => {
    if (!path || !available) return;
    let made: string | undefined;
    let gone = false;
    setPicture({ state: "loading" });
    store.download(path, mime).then(
      (blob) => {
        if (!gone) setPicture({ state: "ready", url: (made = URL.createObjectURL(blob)) });
      },
      (error: unknown) => {
        console.warn("Couldn't load attachment", error);
        if (!gone) setPicture({ state: "none" });
      },
    );
    return () => {
      gone = true;
      if (made) URL.revokeObjectURL(made);
      setPicture({ state: "none" });
    };
  }, [store, path, mime, available]);

  return picture;
}
