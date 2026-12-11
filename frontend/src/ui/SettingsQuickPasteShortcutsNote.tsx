import type { JSX } from "react";

/** Read-only shortcut help for quick-paste settings (no per-key customization). */
export function SettingsQuickPasteShortcutsNote(): JSX.Element {
  return (
    <section
      className="settings-browse-group settings-quick-paste-shortcuts-note"
      aria-labelledby="settings-quick-paste-shortcuts-heading"
    >
      <h3 id="settings-quick-paste-shortcuts-heading" className="settings-group-heading">
        快捷操作
      </h3>
      <div className="settings-flow-list">
        <p className="settings-quick-paste-shortcuts-note__text">
          按住便捷粘贴快捷键时，<kbd>Alt</kbd> 为引导键；以下按键仅在列表打开时生效。松开 <kbd>Alt</kbd> 粘贴选中项，或执行已武装的操作。
        </p>
        <p className="settings-quick-paste-shortcuts-note__text">
          切换条目：上下滚动<strong>鼠标滚轮</strong>（向上选上一项、向下选下一项，到头循环），也可用方向键{" "}
          <kbd>↑</kbd>/<kbd>↓</kbd>；按 <kbd>Q</kbd> 选上一项，连按 <kbd>`</kbd> 选下一项。
        </p>
        <ul className="settings-quick-paste-shortcuts-note__list">
          <li>
            <strong>滚轮</strong> 上/下 或 <kbd>↑</kbd>/<kbd>↓</kbd>：切换选中条目（循环）
          </li>
          <li>
            按 <kbd>1</kbd>：主操作（文本类条目通常为模拟输入）
          </li>
          <li>
            按 <kbd>2</kbd>：次操作（如打开链接或本地路径）
          </li>
          <li>
            按 <kbd>D</kbd>：删除当前条目
          </li>
          <li>
            按 <kbd>E</kbd>：粘贴并发送回车
          </li>
          <li>
            按 <kbd>F</kbd>：以当前项为终点准备连续粘贴（先进先出）；松开 <kbd>Alt</kbd> 只准备队列，不立即粘贴，之后每次便捷粘贴只贴队列头一条
          </li>
          <li>
            图片条目可点「贴图」（需已安装 Snipaste 或 PixPin）
          </li>
          <li>
            <kbd>Esc</kbd> 取消当前会话
          </li>
        </ul>
      </div>
    </section>
  );
}
