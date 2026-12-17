import fixture from "../../../ui-design/ceabox.fixture.json";

export const ceaBoxPreviewSources = ["all", "favorite", "clipboard"] as const;
export type CeaBoxPreviewSource = typeof ceaBoxPreviewSources[number];

export type CeaBoxPreviewItem = {
  id: string;
  source: Exclude<CeaBoxPreviewSource, "all">;
  kind: "text" | "link" | "file" | "image" | "code";
  title: string;
  subtitle: string;
  content: string;
  context: string;
  time: string;
  aliases: string[];
};

/** Fictional, local-only design data. No clipboard or host APIs are used. */
export const ceaBoxPreviewItems = fixture.items as CeaBoxPreviewItem[];

const defaultItemIds = new Set(fixture.defaultItemIds);
const defaultItemOrder = new Map(fixture.defaultItemIds.map((id, index) => [id, index]));

function normalize(value: string): string {
  return value.normalize("NFKC").toLocaleLowerCase("en-US").trim().replace(/\s+/gu, " ");
}

function scoreToken(item: CeaBoxPreviewItem, token: string): number {
  const title = normalize(item.title);
  if (title === token) return 100;
  if (title.startsWith(token)) return 90;
  if (title.includes(token)) return 75;

  // Aliases are hand-written fixture examples, not native pinyin/transliteration.
  const aliases = item.aliases.map(normalize);
  if (aliases.includes(token)) return 65;
  if (aliases.some((alias) => alias.startsWith(token))) return 55;
  if (normalize(item.subtitle).includes(token)) return 45;
  if (normalize(item.context).includes(token)) return 35;
  if (aliases.some((alias) => alias.includes(token))) return 30;
  return normalize(item.content).includes(token) ? 20 : 0;
}

/** Simple fixture matching for the design stage; does not model the native engine. */
export function filterCeaBoxPreviewItems(
  query: string,
  source: CeaBoxPreviewSource,
): CeaBoxPreviewItem[] {
  const tokens = normalize(query).split(" ").filter(Boolean);
  const candidates = ceaBoxPreviewItems
    .map((item, originalIndex) => ({ item, originalIndex }))
    .filter(({ item }) => source === "all" || item.source === source);

  if (tokens.length === 0) {
    if (source !== "all") return candidates.map(({ item }) => item);
    // Four common favorites plus six recent history items, with no pseudo-results.
    return candidates
      .filter(({ item }) => defaultItemIds.has(item.id))
      .sort((a, b) => defaultItemOrder.get(a.item.id)! - defaultItemOrder.get(b.item.id)!)
      .map(({ item }) => item);
  }

  return candidates
    .map((candidate) => {
      const scores = tokens.map((token) => scoreToken(candidate.item, token));
      return { ...candidate, score: scores.every((score) => score > 0) ? scores.reduce((sum, score) => sum + score, 0) : 0 };
    })
    .filter(({ score }) => score > 0)
    .sort((a, b) =>
      b.score - a.score
      // Favorite priority only breaks equivalent relevance; other sources stay relevant.
      || Number(b.item.source === "favorite") - Number(a.item.source === "favorite")
      || a.originalIndex - b.originalIndex,
    )
    .map(({ item }) => item);
}
