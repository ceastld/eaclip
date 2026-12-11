import type { FavorItemDetailDto } from "../core/apiClient";

const now = new Date().toISOString();

function sample(id: string, kind: string, partial: Partial<FavorItemDetailDto>): FavorItemDetailDto {
  return {
    id,
    parentId: "",
    title: partial.title ?? "",
    summary: partial.summary ?? "",
    kind,
    isFolder: false,
    children: [],
    createTime: now,
    updateTime: now,
    rawJson: "{}",
    bodyText: partial.bodyText,
    htmlData: partial.htmlData,
    htmlSourceUrl: partial.htmlSourceUrl,
    qqRichText: partial.qqRichText,
    filePaths: partial.filePaths,
    actionId: partial.actionId,
    actionTitle: partial.actionTitle,
    executeParam: partial.executeParam,
    stepData: partial.stepData,
    command: partial.command,
    linkUrl: partial.linkUrl,
    linkTitle: partial.linkTitle
  };
}

export type FavoriteEditorDevSample = {
  readonly key: string;
  readonly label: string;
  readonly detail: FavorItemDetailDto;
};

export const favoriteEditorDevSamples: readonly FavoriteEditorDevSample[] = [
  {
    key: "text",
    label: "文本 TextClipItem",
    detail: sample("dev-text", "TextClipItem", {
      title: "示例文本收藏",
      bodyText: "Hello, favorites editor!\n第二行内容"
    })
  },
  {
    key: "html",
    label: "HTML HtmlClipItem",
    detail: sample("dev-html", "HtmlClipItem", {
      title: "示例 HTML",
      bodyText: "纯文本摘要",
      htmlData: "<p><strong>Hello</strong> <em>HTML</em></p>",
      htmlSourceUrl: "https://example.com/page"
    })
  },
  {
    key: "qq",
    label: "QQ 富文本 QQRichTextItem",
    detail: sample("dev-qq", "QQRichTextItem", {
      title: "QQ 富文本",
      bodyText: "plain fallback",
      htmlData: "<p>html body</p>",
      qqRichText: "<Msg><Text>QQ XML sample</Text></Msg>"
    })
  },
  {
    key: "file",
    label: "文件 FileClipItem",
    detail: sample("dev-file", "FileClipItem", {
      title: "常用文档",
      filePaths: [
        "C:\\Users\\Public\\Documents\\readme.txt",
        "D:\\Projects\\notes.md",
        "\\\\server\\share\\report.pdf",
        "C:\\Users\\Example\\AppData\\Local\\Programs\\Quicker\\StartupScripts\\clip-host\\config\\themes\\default\\palette.json",
        "C:\\Projects\\eaclip\\frontend\\src\\ui\\components\\very\\deep\\nested\\ClipItemFilePathListEditor.tsx",
        "/home/user/workspace/monorepo/packages/tools/src/utils/path/format.ts"
      ]
    })
  },
  {
    key: "image",
    label: "图片 ImageClipItem",
    detail: sample("dev-image", "ImageClipItem", {
      title: "截图示例"
    })
  },
  {
    key: "link",
    label: "链接 LinkClipItem",
    detail: sample("dev-link", "LinkClipItem", {
      title: "收藏备注标题",
      linkTitle: "Quicker 官网",
      linkUrl: "https://getquicker.net"
    })
  },
  {
    key: "action",
    label: "Quicker 动作 ActionClipItem",
    detail: sample("dev-action", "ActionClipItem", {
      title: "运行动作",
      actionId: "28b6dafa-25a2-4d2c-ad89-cb056b230825",
      actionTitle: "剪贴板 pre",
      executeParam: "input1=value1\ninput2=hello"
    })
  },
  {
    key: "steps",
    label: "动作步骤 StepClipItem",
    detail: sample("dev-steps", "StepClipItem", {
      title: "多步骤",
      stepData: "step://run?id=demo\nparam=1"
    })
  },
  {
    key: "cmd",
    label: "命令 CmdClipItem",
    detail: sample("dev-cmd", "CmdClipItem", {
      title: "打开目录",
      command: "explorer.exe %USERPROFILE%\\Downloads"
    })
  },
  {
    key: "folder",
    label: "收藏夹 FavoriteClipItem",
    detail: {
      id: "dev-folder",
      parentId: "",
      title: "示例子文件夹",
      summary: "",
      kind: "FavoriteClipItem",
      isFolder: true,
      children: ["dev-text"],
      createTime: now,
      updateTime: now,
      rawJson: "{}"
    }
  }
];
