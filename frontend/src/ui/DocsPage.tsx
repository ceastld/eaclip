import { useEffect, useState } from "react";
import { clipApi } from "../core/apiClient";
import { HelpHub } from "./HelpHub";

export function DocsPage(): JSX.Element {
  const [version, setVersion] = useState("");
  useEffect(() => {
    let active = true;
    void clipApi.appInfo().then(({ clipHost }) => {
      if (active) setVersion(clipHost.fileVersion || clipHost.assemblyVersion || "");
    }).catch(() => { /* The guides remain available without version metadata. */ });
    return () => { active = false; };
  }, []);

  return <div className="app settings-page docs-page settings-page--main-embed">
    <main className="docs-content"><HelpHub language="zh" version={version} /></main>
  </div>;
}
