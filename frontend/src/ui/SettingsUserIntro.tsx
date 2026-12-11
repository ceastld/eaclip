import type { JSX } from "react";
import { Link } from "react-router-dom";

/** Settings catalog id for UserConfig (SettingsFormFacade: user / UserConfig). */
export const USER_SETTINGS_CONFIG_ID = "user";

/** @deprecated Use {@link USER_SETTINGS_CONFIG_ID}; kept for deep links that still use /settings/explorer. */
export const EXPLORER_SETTINGS_CONFIG_ID = USER_SETTINGS_CONFIG_ID;

/**
 * Usage guidance for Explorer history and file-dialog folder navigation.
 */
export function SettingsUserIntro(): JSX.Element {
  return (
    <section className="settings-user-intro" aria-labelledby="settings-user-intro-heading">
      <h3 id="settings-user-intro-heading" className="settings-user-intro-title">
        文件夹跳转与重开
      </h3>
      <p className="settings-user-intro-lead">
        在“打开”或“另存为”窗口中唤起文件菜单，再选择目标文件夹，即可切换到该目录。
      </p>
      <ul className="settings-user-intro-list">
        <li>
          <strong>最近关闭的文件夹</strong>：在文件菜单的“打开的文件夹 → 重开”中选择；关闭记录后，已有历史仍可使用。
        </li>
        <li>
          <strong>记录与显示数量</strong>：分别控制保留的历史数量和重开菜单的显示数量；调小上限后，在下次写入新记录时清理超出部分。
        </li>
        <li>
          <Link to="/main/settings/menu_file">文件菜单设置</Link>：维护常用目录，以及打开的文件夹的展示方式。
        </li>
      </ul>
    </section>
  );
}

/** @deprecated Use {@link SettingsUserIntro}. */
export const SettingsExplorerIntro = SettingsUserIntro;
