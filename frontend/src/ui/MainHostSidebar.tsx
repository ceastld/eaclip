import { useEffect, useMemo, useState } from "react";
import { NavLink, useLocation } from "react-router-dom";

import { clipApi } from "../core/apiClient";
import {
  buildMainHostSidebarNav,
  isMainHostSidebarNavActive,
  type MainHostSidebarNavItem
} from "../core/mainHostSidebarNav";
import {
  getMainHostSettingsCatalogIds,
  publishMainHostSettingsCatalog,
  resolveMainHostSidebarCatalogIds,
  subscribeMainHostSettingsCatalog
} from "../core/mainHostSettingsNavBridge";
import { ClipListItemFaIcon } from "./clipListItemFaIcons";

function SidebarNavLink({ item }: { item: MainHostSidebarNavItem }): JSX.Element {
  const location = useLocation();

  return (
    <NavLink
      to={item.to}
      end={item.end}
      className={({ isActive }) =>
        [
          "main-host-sidebar-link",
          isMainHostSidebarNavActive(location.pathname, item, isActive) ? "is-active" : ""
        ]
          .filter(Boolean)
          .join(" ")
      }
    >
      <ClipListItemFaIcon glyph={item.icon} className="main-host-sidebar-link-icon" size={16} />
      <span className="main-host-sidebar-link-label">{item.label}</span>
    </NavLink>
  );
}

export function MainHostSidebar(): JSX.Element {
  const [catalogConfigIds, setCatalogConfigIds] = useState<readonly string[]>(() =>
    resolveMainHostSidebarCatalogIds(getMainHostSettingsCatalogIds())
  );

  useEffect(
    () =>
      subscribeMainHostSettingsCatalog((ids) => {
        setCatalogConfigIds(resolveMainHostSidebarCatalogIds(ids));
      }),
    []
  );

  useEffect(() => {
    let disposed = false;

    const loadCatalog = (): void => {
      void (async () => {
        try {
          const catalog = await clipApi.getConfigCatalog();
          if (disposed) {
            return;
          }

          const ids = (catalog.configs ?? [])
            .filter((cfg) => cfg.id !== "dataLocation")
            .map((cfg) => cfg.id);
          if (ids.length > 0) {
            publishMainHostSettingsCatalog(ids);
          }
        } catch {
          // Sidebar keeps fallback catalog ids until SettingsPage publishes a fresh list.
        }
      })();
    };

    let cancelScheduledLoad: () => void;
    if (typeof window.requestIdleCallback === "function") {
      const idleId = window.requestIdleCallback(loadCatalog, { timeout: 1200 });
      cancelScheduledLoad = () => window.cancelIdleCallback(idleId);
    } else {
      const timer = window.setTimeout(loadCatalog, 500);
      cancelScheduledLoad = () => window.clearTimeout(timer);
    }

    return () => {
      disposed = true;
      cancelScheduledLoad();
    };
  }, []);

  const navItems = useMemo(
    () => buildMainHostSidebarNav(new Set(catalogConfigIds)),
    [catalogConfigIds]
  );

  return (
    <aside className="main-host-sidebar" aria-label="主窗口导航">
      <nav className="main-host-sidebar-nav" aria-label="导航">
        {[
          { label: "常用", ids: ["home", "global", "trigger", "quickPaste", "clip"] },
          { label: "工具与连接", ids: ["mobileSync", "lan", "panel", "textAction", "menu", "sync"] },
          { label: "管理", ids: ["data", "docs"] }
        ].map((group) => {
          const items = group.ids.flatMap((id) => navItems.filter((item) => item.id === id));
          return items.length ? (
            <div key={group.label} className="main-host-sidebar-group">
              <div className="main-host-sidebar-section-label">{group.label}</div>
              {items.map((item) => <SidebarNavLink key={item.id} item={item} />)}
            </div>
          ) : null;
        })}
      </nav>
    </aside>
  );
}
