import { useEffect, useState } from "react";
import { clipApi, type ClipAppInfoDto } from "../core/apiClient";

function formatValue(value: string | number | boolean | null | undefined): string {
  if (value === null || value === undefined || value === "") {
    return "—";
  }
  if (typeof value === "boolean") {
    return value ? "是" : "否";
  }
  return String(value);
}

function InfoRow(props: { label: string; value: string | number | boolean | null | undefined }): JSX.Element {
  return (
    <div className="doc-software-info-row">
      <dt>{props.label}</dt>
      <dd>{formatValue(props.value)}</dd>
    </div>
  );
}

export function SoftwareInfoPanel(): JSX.Element {
  const [info, setInfo] = useState<ClipAppInfoDto | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    void clipApi
      .appInfo()
      .then((data) => {
        if (!cancelled) {
          setInfo(data);
          setError(null);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setInfo(null);
          setError(err instanceof Error ? err.message : "无法读取软件信息");
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  if (loading) {
    return <p className="doc-software-info-muted">正在读取版本信息…</p>;
  }

  if (error) {
    return <p className="doc-software-info-muted">{error}</p>;
  }

  if (!info) {
    return <p className="doc-software-info-muted">暂无软件信息。</p>;
  }

  const clipHostVersion = info.clipHost.fileVersion ?? info.clipHost.assemblyVersion;
  const buildLabel = info.clipHost.isDebugConfiguration ? "Debug" : "Release";

  return (
    <div className="doc-software-info">
      <section className="doc-software-info-section">
        <h2>ClipHost</h2>
        <dl className="doc-software-info-list">
          <InfoRow label="版本" value={clipHostVersion} />
          <InfoRow label="程序集版本" value={info.clipHost.assemblyVersion} />
          <InfoRow label="构建配置" value={buildLabel} />
          <InfoRow label="运行时" value={info.clipHost.runtime} />
        </dl>
      </section>

      <section className="doc-software-info-section">
        <h2>Quicker 插件</h2>
        {info.quicker.connected ? (
          <dl className="doc-software-info-list">
            <InfoRow label="连接状态" value="已连接" />
            <InfoRow label="插件版本" value={info.quicker.pluginVersion} />
            <InfoRow label="Quicker 版本" value={info.quicker.quickerVersion} />
            <InfoRow label="RPC 协议版本" value={info.quicker.protocolVersion} />
          </dl>
        ) : (
          <p className="doc-software-info-muted">
            {info.quicker.error ?? info.quicker.hint ?? "未连接到 Quicker 插件。"}
          </p>
        )}
      </section>
    </div>
  );
}
