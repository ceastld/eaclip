// Design fixtures only. Nothing in this module reads or writes product settings.
export type TextRuleKind = "Internal" | "SingleReplace" | "Pair" | "Send" | "ZExpression" | "QuickerAction";
export type TextRulePreview = {
  id: string; title: string; group: string; description: string; kind: TextRuleKind;
  common: boolean; operation: string; find: string; replacement: string; regex: boolean;
  prefix: string; suffix: string; body: string; sample: string; output: string; exampleSignature: string;
};

export const TEXT_RULE_KIND_LABELS: Record<TextRuleKind, string> = {
  Internal: "内置处理", SingleReplace: "查找替换", Pair: "前后缀", Send: "发送文本",
  ZExpression: "表达式", QuickerAction: "Quicker 动作"
};

type Seed = [string, string, TextRuleKind, string, string, string];
const seeds: Seed[] = [
  ["去除空行", "清理", "Internal", "保留正文分行，去掉多余空行", "第一行\n\n第二行\n\n第三行", "第一行\n第二行\n第三行"],
  ["去除空白行", "清理", "Internal", "同时去掉只有空格或制表符的行", "第一行\n   \n第二行", "第一行\n第二行"],
  ["规范粘贴", "清理", "Internal", "整理从 PDF / 论文复制的断行与空白", "这是从论文复制的\n一段文字。", "这是从论文复制的一段文字。"],
  ["去掉行首空格", "清理", "SingleReplace", "清理每行开头的多余空格", "   项目 A\n  项目 B", "项目 A\n项目 B"],
  ["去掉行尾空格", "清理", "SingleReplace", "清理每行末尾的空白字符", "项目 A   \n项目 B  ", "项目 A\n项目 B"],
  ["合并连续空格", "清理", "SingleReplace", "将连续空格替换为一个空格", "整理   会议  记录", "整理 会议 记录"],
  ["移除零宽字符", "清理", "SingleReplace", "清理复制内容中的不可见字符", "项目\u200b说明", "项目说明"],
  ["去掉网页引用标记", "清理", "SingleReplace", "移除正文中的引用序号", "剪贴板工具[1]使用说明[2]", "剪贴板工具使用说明"],
  ["中文逗号转英文", "替换", "SingleReplace", "将中文逗号替换为英文逗号", "苹果，香蕉，橘子", "苹果,香蕉,橘子"],
  ["英文逗号转中文", "替换", "SingleReplace", "将英文逗号替换为中文逗号", "苹果,香蕉,橘子", "苹果，香蕉，橘子"],
  ["制表符转空格", "替换", "SingleReplace", "将制表符替换为四个空格", "名称\t数量", "名称    数量"],
  ["换行转空格", "替换", "SingleReplace", "将多行文字合并为一段", "整理\n会议\n记录", "整理 会议 记录"],
  ["空格转换行", "替换", "SingleReplace", "将空格分隔的内容逐项分行", "苹果 香蕉 橘子", "苹果\n香蕉\n橘子"],
  ["替换部门名称", "替换", "SingleReplace", "将旧部门名称更新为新名称", "请联系产品一部", "请联系产品设计部"],
  ["替换文档域名", "替换", "SingleReplace", "将旧文档链接替换为示例域名", "https://old.example.com/help", "https://docs.example.com/help"],
  ["删除示例前缀", "替换", "SingleReplace", "去掉每项开头的固定文字", "示例：项目说明", "项目说明"],
  ["格式化 JSON", "开发", "Internal", "展开缩进，让 JSON 更容易阅读", '{"name":"ClipHost","ready":true}', '{\n  "name": "ClipHost",\n  "ready": true\n}'],
  ["压缩 JSON", "开发", "Internal", "移除 JSON 中的格式空白", '{\n  "name": "ClipHost",\n  "ready": true\n}', '{"name":"ClipHost","ready":true}'],
  ["添加代码反引号", "开发", "Pair", "将文字包裹为行内代码", "ClipHost", "`ClipHost`"],
  ["添加代码块", "开发", "Pair", "将多行文本包裹为代码块", "const ready = true;", "```\nconst ready = true;\n```"],
  ["添加双引号", "开发", "Pair", "将文本包裹为双引号字符串", "ClipHost", '"ClipHost"'],
  ["添加单引号", "开发", "Pair", "将文本包裹为单引号字符串", "ClipHost", "'ClipHost'"],
  ["生成环境变量名", "开发", "ZExpression", "通过表达式转换变量名称", "clip host port", "CLIP_HOST_PORT"],
  ["打开网址处理动作", "开发", "QuickerAction", "启动已有动作，后续由该动作自行处理", "剪贴板 工具", ""],
  ["加粗文字", "格式", "Pair", "给文本加上 Markdown 加粗标记", "项目说明", "**项目说明**"],
  ["斜体文字", "格式", "Pair", "给文本加上 Markdown 斜体标记", "项目说明", "*项目说明*"],
  ["删除线", "格式", "Pair", "给文本加上 Markdown 删除线标记", "过期说明", "~~过期说明~~"],
  ["添加引用", "格式", "Pair", "给文本加上引用前缀", "设计要容易理解", "> 设计要容易理解"],
  ["添加无序列表", "格式", "Pair", "给每项加上列表前缀", "项目 A", "- 项目 A"],
  ["添加任务框", "格式", "Pair", "将内容变为待办事项", "检查更新说明", "- [ ] 检查更新说明"],
  ["添加中文括号", "格式", "Pair", "用中文全角括号包裹内容", "待确认", "（待确认）"],
  ["添加书名号", "格式", "Pair", "用书名号包裹选中文字", "使用说明", "《使用说明》"],
  ["会议记录框架", "模板", "Send", "发送固定的会议记录结构", "", "议题：\n结论：\n待办："],
  ["问题反馈框架", "模板", "Send", "发送现象与复现步骤模板", "", "问题现象：\n复现步骤：\n预期结果："],
  ["每日工作记录", "模板", "Send", "发送今日计划与完成事项结构", "", "今日计划：\n已完成：\n待跟进："],
  ["邮件落款", "模板", "Send", "发送固定的邮件结束语", "", "感谢，祝好。"],
  ["打开翻译动作", "工作流", "QuickerAction", "启动已有翻译动作，不返回处理文本", "A useful clipboard manager", ""],
  ["整理为标题", "工作流", "ZExpression", "用已有表达式整理标题文字", "  项目说明  ", "项目说明"],
  ["提取链接", "工作流", "ZExpression", "通过表达式提取文本中的链接", "说明：https://example.com/help", "https://example.com/help"],
  ["打开笔记动作", "工作流", "QuickerAction", "启动已有笔记动作，由动作自身处理", "设计讨论记录", ""]
];

export function createTextRuleFixtures(): TextRulePreview[] {
  return seeds.map(([title, group, kind, description, sample, output], index) => {
    let find = "", replacement = "", prefix = "", suffix = "";
    if (kind === "SingleReplace") {
      const replacements: Record<string, [string, string]> = {
        "中文逗号转英文": ["，", ","], "英文逗号转中文": [",", "，"], "制表符转空格": ["\t", "    "],
        "换行转空格": ["\n", " "], "空格转换行": [" ", "\n"], "替换部门名称": ["产品一部", "产品设计部"],
        "替换文档域名": ["old.example.com", "docs.example.com"], "删除示例前缀": ["示例：", ""],
        "去掉行首空格": ["^ +", ""], "去掉行尾空格": [" +$", ""], "合并连续空格": [" +", " "],
        "移除零宽字符": ["\u200b", ""], "去掉网页引用标记": ["\\[\\d+\\]", ""]
      };
      [find, replacement] = replacements[title] ?? ["", ""];
    } else if (kind === "Pair") {
      const at = output.indexOf(sample); prefix = output.slice(0, at); suffix = output.slice(at + sample.length);
    }
    const expressions: Record<string, string> = { "生成环境变量名": '$={text}.ToUpperInvariant().Replace(" ", "_")', "整理为标题": "$={text}.Trim()", "提取链接": '$=System.Text.RegularExpressions.Regex.Match({text}, "https?://\\\\S+").Value' };
    const rule: TextRulePreview = { id: `rule-${index + 1}`, title, group, kind, description, common: [0, 5, 8, 16, 18, 24].includes(index),
      operation: title, find, replacement, prefix, suffix, regex: [3, 4, 5, 7].includes(index),
      body: kind === "Send" ? output : kind === "ZExpression" ? expressions[title] : "", sample, output, exampleSignature: "" };
    rule.exampleSignature = textRuleEffectSignature(rule);
    return rule;
  });
}

function textRuleEffectSignature(rule: TextRulePreview): string {
  return JSON.stringify([rule.kind, rule.operation, rule.find, rule.replacement, rule.regex, rule.prefix, rule.suffix, rule.body]);
}

export function filterTextRuleFixtures(rules: TextRulePreview[], group: string, query: string): TextRulePreview[] {
  const words = query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return rules.filter((rule) => (group === "all" || (group === "common" ? rule.common : rule.group === group))
    && words.every((word) => [rule.title, rule.group, rule.description, TEXT_RULE_KIND_LABELS[rule.kind]].join(" ").toLocaleLowerCase().includes(word)));
}

export function previewTextRule(rule: TextRulePreview, input: string): { text: string; limited: boolean } {
  const fixedExample = () => ({ text: rule.exampleSignature === textRuleEffectSignature(rule) && input === rule.sample
    ? rule.output : "此规则暂无固定效果示例", limited: true });
  if (rule.kind === "QuickerAction") return { text: "启动指定的 Quicker 动作。后续由动作自身处理，此入口不返回处理文本。", limited: true };
  if (rule.kind === "ZExpression") return fixedExample();
  if (rule.kind === "Internal" && rule.operation === "规范粘贴") return fixedExample();
  if (rule.kind === "Send") return { text: rule.body, limited: false };
  if (rule.kind === "Pair") return { text: rule.prefix + input + rule.suffix, limited: false };
  if (rule.kind === "SingleReplace") {
    if (!rule.regex) return { text: rule.find ? input.split(rule.find).join(rule.replacement) : input, limited: false };
    // Only known fixture patterns run here. Never execute an arbitrary expression or regular expression.
    if (rule.find === "^ +") return { text: input.replace(/^ +/gm, rule.replacement), limited: false };
    if (rule.find === " +$") return { text: input.replace(/ +$/gm, rule.replacement), limited: false };
    if (rule.find === " +") return { text: input.replace(/ +/g, rule.replacement), limited: false };
    return fixedExample();
  }
  if (rule.operation === "去除空行") return { text: input.split("\n").filter((line) => line !== "").join("\n"), limited: false };
  if (rule.operation === "去除空白行") return { text: input.split("\n").filter((line) => line.trim() !== "").join("\n"), limited: false };
  if (rule.operation.includes("JSON")) {
    try { return { text: JSON.stringify(JSON.parse(input), null, rule.operation === "格式化 JSON" ? 2 : undefined), limited: false }; }
    catch { return { text: "请输入有效的 JSON。", limited: false }; }
  }
  return { text: input, limited: false };
}
