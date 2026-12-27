import { type ComponentType, useEffect, useState } from "react";
import { applyPrefs } from "./app/prefs";

/** The server sends only the page around the app: it can't read projects and never runs Loro. */
export function ClientOnly({ load }: { load: () => Promise<ComponentType> }) {
  const [loaded, setLoaded] = useState<{ Page: ComponentType }>();
  const [failure, setFailure] = useState<unknown>();
  useEffect(() => {
    applyPrefs();
    load().then((Page) => setLoaded({ Page }), setFailure);
  }, [load]);
  if (failure) throw failure;
  return loaded ? <loaded.Page /> : <p className="notice">Loading…</p>;
}
