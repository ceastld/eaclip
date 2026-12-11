import {
  ClipListItemFaIcon,
  faLightBolt,
  faLightFile,
  faLightFolderOpen,
  faLightFolderPlus,
  faLightLink,
  faLightListOl,
  faLightText
} from "./clipListItemFaIcons";

export type FavoritesAddMenuProps = {
  onAddText: () => void;
  onManageFolders: () => void;
  onAddAction: () => void;
  onAddCurrentLink: () => void;
  onAddFolders: () => void;
  onAddFiles: () => void;
  onAddBatchText: () => void;
};

export function FavoritesAddMenu(props: FavoritesAddMenuProps): JSX.Element {
  const {
    onAddText,
    onManageFolders,
    onAddAction,
    onAddCurrentLink,
    onAddFolders,
    onAddFiles,
    onAddBatchText
  } = props;

  return (
    <div className="favorites-add-menu" role="menu" aria-label="添加收藏">
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onAddText}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightText} />
        </span>
        <span className="favorites-add-menu-label">添加文本</span>
      </button>
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onManageFolders}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightFolderOpen} />
        </span>
        <span className="favorites-add-menu-label">管理收藏夹…</span>
      </button>
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onAddAction}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightBolt} />
        </span>
        <span className="favorites-add-menu-label">添加动作</span>
      </button>
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onAddCurrentLink}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightLink} />
        </span>
        <span className="favorites-add-menu-label">添加当前打开网址</span>
      </button>
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onAddFolders}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightFolderPlus} />
        </span>
        <span className="favorites-add-menu-label">添加文件夹</span>
      </button>
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onAddFiles}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightFile} />
        </span>
        <span className="favorites-add-menu-label">添加文件</span>
      </button>
      <button type="button" role="menuitem" className="favorites-add-menu-item" onClick={onAddBatchText}>
        <span className="favorites-add-menu-icon-slot" aria-hidden>
          <ClipListItemFaIcon className="favorites-add-menu-icon" glyph={faLightListOl} />
        </span>
        <span className="favorites-add-menu-label">批量添加文本</span>
      </button>
    </div>
  );
}
