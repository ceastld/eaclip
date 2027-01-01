export type TextActionTypeId =
  | "Internal"
  | "SingleReplace"
  | "ZExpression"
  | "QuickerAction"
  | "Pair"
  | "Send";

export const TEXT_ACTION_OBJ_TYPE: Record<TextActionTypeId, number> = {
  Internal: 1,
  SingleReplace: 2,
  ZExpression: 4,
  QuickerAction: 5,
  Pair: 6,
  Send: 7
};

export type TextActionEnumOption = {
  id: string;
  label: string;
};

export type TextActionTypeOption = TextActionEnumOption & {
  needInput: boolean;
};

export type TextActionDto = {
  id: string;
  title: string;
  description: string;
  type: TextActionTypeId;
  typeLabel: string;
  simulate: boolean;
  simulateDelay: number;
  group: string;
  summary: string;
  needInput: boolean;
  data: Record<string, unknown> | null;
};

export type TextActionListResponse = {
  actions: TextActionDto[];
  types: TextActionTypeOption[];
  internalTypes: TextActionEnumOption[];
  regexOptions: TextActionEnumOption[];
};

export type TextActionUpsertRequest = {
  id?: string | null;
  title: string;
  description: string;
  type: TextActionTypeId;
  simulate: boolean;
  simulateDelay: number;
  group: string;
  data: Record<string, unknown>;
};

export type TextActionEditorDraft = {
  id: string | null;
  title: string;
  description: string;
  type: TextActionTypeId;
  simulate: boolean;
  simulateDelay: number;
  group: string;
  data: Record<string, unknown>;
};

export function createDefaultTextActionData(type: TextActionTypeId): Record<string, unknown> {
  switch (type) {
    case "Internal":
      return { ObjType: TEXT_ACTION_OBJ_TYPE.Internal, Type: "RemoveEmptyLine" };
    case "SingleReplace":
      return {
        ObjType: TEXT_ACTION_OBJ_TYPE.SingleReplace,
        Pattern: "",
        ReplaceMent: "",
        EscapePattern: false,
        EscapeReplaceMent: true,
        UseRegex: false,
        Options: 0
      };
    case "ZExpression":
      return { ObjType: TEXT_ACTION_OBJ_TYPE.ZExpression, Expresstion: "$={text}" };
    case "QuickerAction":
      return { ObjType: TEXT_ACTION_OBJ_TYPE.QuickerAction, Id: "", WaitResult: false };
    case "Pair":
      return {
        ObjType: TEXT_ACTION_OBJ_TYPE.Pair,
        Prefix: "",
        Suffix: "",
        MultiLines: false,
        Trim: false
      };
    case "Send":
      return { ObjType: TEXT_ACTION_OBJ_TYPE.Send, Text: "" };
    default:
      return { ObjType: TEXT_ACTION_OBJ_TYPE.SingleReplace, Pattern: "", ReplaceMent: "" };
  }
}

export function toEditorDraft(action: TextActionDto | null, group = ""): TextActionEditorDraft {
  const type = (action?.type ?? "SingleReplace") as TextActionTypeId;
  return {
    id: action?.id ?? null,
    title: action?.title ?? "",
    description: action?.description ?? "",
    type,
    simulate: action?.simulate ?? false,
    simulateDelay: action?.simulateDelay ?? 0,
    group: action?.group ?? group,
    data: {
      ...createDefaultTextActionData(type),
      ...(action?.data ?? {})
    }
  };
}

export function buildTextActionUpsertPayload(draft: TextActionEditorDraft): TextActionUpsertRequest {
  return {
    id: draft.id,
    title: draft.title.trim(),
    description: draft.description.trim(),
    type: draft.type,
    simulate: draft.simulate,
    simulateDelay: draft.simulateDelay,
    group: draft.group.trim(),
    data: {
      ...createDefaultTextActionData(draft.type),
      ...draft.data,
      ObjType: TEXT_ACTION_OBJ_TYPE[draft.type]
    }
  };
}

export function buildTextActionGroups(actions: TextActionDto[]): string[] {
  const groups = new Set<string>();
  for (const action of actions) {
    const group = action.group?.trim();
    if (group) {
      groups.add(group);
    }
  }
  return [...groups].sort((a, b) => a.localeCompare(b, "zh-CN"));
}

export function filterTextActionsByGroup(
  actions: TextActionDto[],
  groupFilter: "all" | "ungrouped" | string
): TextActionDto[] {
  if (groupFilter === "all") {
    return actions;
  }
  if (groupFilter === "ungrouped") {
    return actions.filter((action) => !action.group?.trim());
  }
  return actions.filter((action) => action.group?.trim() === groupFilter);
}

export function regexOptionFlags(data: Record<string, unknown>, optionId: string): boolean {
  const options = Number(data.Options ?? 0);
  const bit = regexOptionBit(optionId);
  return bit > 0 ? (options & bit) === bit : false;
}

export function toggleRegexOption(
  data: Record<string, unknown>,
  optionId: string,
  enabled: boolean
): Record<string, unknown> {
  const bit = regexOptionBit(optionId);
  if (bit <= 0) {
    return data;
  }
  const options = Number(data.Options ?? 0);
  const next = enabled ? options | bit : options & ~bit;
  return { ...data, Options: next };
}

function regexOptionBit(optionId: string): number {
  switch (optionId) {
    case "IgnoreCase":
      return 0x1;
    case "Multiline":
      return 0x2;
    case "ExplicitCapture":
      return 0x4;
    case "Singleline":
      return 0x10;
    case "IgnorePatternWhitespace":
      return 0x20;
    case "RightToLeft":
      return 0x40;
    default:
      return 0;
  }
}
