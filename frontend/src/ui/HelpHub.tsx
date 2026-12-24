import { useEffect, useRef, useState } from "react";
import { clipApi } from "../core/apiClient";
import { copyTextToClipboard } from "../core/copyTextToClipboard";
import { CLIPBOARD_QQ_GROUP_JOIN_URL, CLIPBOARD_QQ_GROUP_NUMBER } from "../docs/aboutLinks";
import { DocCommandCatalog } from "./DocCommandCatalog";
import { DonateQrGallery } from "./DonateQrGallery";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./HelpHub.css";

const site = "https://clip.alinko.cc/";
const docs = site + "docs/";
const project = "https://github.com/ceastld/eaclip";
export const updateHistoryUrl = docs + "changelog/";
type Panel = "main" | "commands" | "support";

export function HelpHub({ language, version, preview }: {
  language: "zh" | "en";
  version: string;
  preview?: (message: string) => void;
}): JSX.Element {
  const [panel, setPanel] = useState<Panel>("main");
  const [message, setMessage] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const tr = (zh: string, en: string) => language === "zh" ? zh : en;
  useEffect(() => {
    if (!message) return;
    const timer = window.setTimeout(() => setMessage(""), 2000);
    return () => window.clearTimeout(timer);
  }, [message]);

  const show = (next: Panel) => {
    setPanel(next);
    setMessage("");
    root.current?.parentElement?.scrollTo({ top: 0 });
    root.current?.focus({ preventScroll: true });
  };
  const open = (url: string) => {
    if (preview) return preview(tr("将在浏览器中打开 ", "Would open ") + url);
    void clipApi.openShellUri(url).catch(() => setMessage(tr("无法打开链接", "Unable to open link")));
  };
  const copy = async (text: string) => {
    if (preview) {
      preview(tr("已复制（样例）", "Copied (sample)"));
      return true;
    }
    const ok = await copyTextToClipboard(text);
    setMessage(ok ? tr("已复制", "Copied") : tr("复制失败", "Copy failed"));
    return ok;
  };
  const arrow = <span className="help-arrow" aria-hidden="true">↗</span>;
  const link = (label: string, url: string) =>
    <button type="button" className="help-button" onClick={() => open(url)}>{label}{arrow}</button>;
  const tile = (icon: NextIconName, label: string, detail: string, action: string | (() => void)) =>
    <button type="button" className="help-tile" title={detail}
      onClick={typeof action === "string" ? () => open(action) : action}>
      <NextIcon name={icon} size={18} /><span><strong>{label}</strong><small>{detail}</small></span>
      {typeof action === "string" ? arrow : <NextIcon name="chevron-right" size={12} />}
    </button>;
  const support = tr("联系与支持作者", "Contact & support");
  const commands = tr("命令速查", "Commands");
  return <div ref={root} className="help-hub" tabIndex={-1}>
    {panel === "main" ? <>
      <section>
        <h2>{tr("软件核心", "Project")}</h2>
        <div className="help-core">
          <div className="help-identity">
            <NextIcon name="clipboard" size={30} />
            <div><strong>EaClip</strong> {version && <small>v{version}</small>}
              <small>{tr("开源的 Windows 剪贴板管理器，支持历史搜索、收藏和跨设备互传。",
                "An open-source Windows clipboard manager for search, favorites and device transfers.")}</small></div>
          </div>
          <div className="help-actions">
            {link(tr("项目源码", "Source code"), project)}
            {link(tr("更新记录", "Update history"), updateHistoryUrl)}
            <button className="help-button" type="button" disabled={!version}
              onClick={() => void copy("EaClip " + version)}>{tr("复制版本信息", "Copy version info")}</button>
          </div>
        </div>
      </section>
      <section>
        <h2>{tr("使用帮助", "Help")}</h2>
        <div className="help-tools">
          {preview ? tile("play", tr("首次使用引导", "Getting started"), tr("设置快捷键、隐藏和粘贴方式", "Shortcuts, hiding and pasting"),
            () => preview(tr("将打开首次使用引导", "Would open setup")))
            : tile("play", "快速上手", "查看安装和首次使用说明", docs + "install/")}
          {tile("file", tr("使用文档", "User guide"), tr("查看功能和设置说明", "Features and settings"), docs)}
          {tile("keyboard", tr("快捷键", "Shortcuts"), tr("查找按键和鼠标操作", "Keyboard and mouse controls"), docs + "hotkeys/")}
          {tile("search", tr("常见问题", "Troubleshooting"), tr("排查启动、复制和粘贴问题", "Startup, copy and paste issues"), docs + "faq/")}
          {tile("code", commands, tr("搜索并复制命令示例", "Find and copy examples"), () => show("commands"))}
          {tile("edit", tr("问题反馈", "Give feedback"), tr("报告问题或提出功能建议", "Report a bug or request a feature"), project + "/issues")}
        </div>
      </section>
      <div className="help-actions">{link(tr("官网", "Website"), site)}
        <button className="help-button" type="button" onClick={() => show("support")}>{support}</button>
      </div>
    </> : <>
      <div className="help-actions">
        <button className="help-button" type="button" onClick={() => show("main")}>{tr("‹ 返回帮助", "‹ Back to Help")}</button>
        <strong>{panel === "support" ? support : commands}</strong>
      </div>
      {panel === "commands" ? <>
        <div className="help-actions">{link(tr("命令调用文档", "Command guide"), "https://www.wolai.com/rU43LqAXtZ8xDBNHxtKGni")}</div>
        <DocCommandCatalog copy={copy} />
      </> : <>
        <div className="help-actions">
          {link(tr("Cea 分享的动作", "Cea’s actions"), "https://getquicker.net/User/Actions/113342-Cea")}
          {link("1950946176@qq.com", "mailto:1950946176@qq.com")}
          {link(tr("加入 QQ 群 ", "QQ group ") + CLIPBOARD_QQ_GROUP_NUMBER, CLIPBOARD_QQ_GROUP_JOIN_URL)}
        </div>
        <div className="help-actions">{tr("Quicker 推荐码", "Quicker referral code")} 113342-5249
          <button type="button" className="help-button" onClick={() => void copy("113342-5249")}>{tr("复制", "Copy")}</button>
        </div>
        <section><h2>{tr("赞赏", "Support the author")}</h2><DonateQrGallery /></section>
      </>}
    </>}
    {message && <span role="status">{message}</span>}
  </div>;
}
