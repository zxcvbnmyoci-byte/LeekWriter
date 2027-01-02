export type CreativeVariantKind = 'outline' | 'blueprint' | 'draft'
export type CreativeVariantSlot = 1 | 2 | 3 | 4 | 5 | 6

export const CREATIVE_VARIANT_KINDS: readonly CreativeVariantKind[] = ['outline', 'blueprint', 'draft'] as const
export const CREATIVE_VARIANT_SLOTS: readonly CreativeVariantSlot[] = [1, 2, 3, 4, 5, 6] as const

export interface CreativeVariantEntry {
  kind: CreativeVariantKind
  scopeKey: string
  slot: CreativeVariantSlot
  title: string
  content: string
  updatedAt: string | null
}

export function readSlotContents(group: CreativeVariantGroup): Record<CreativeVariantSlot, string> {
  return Object.fromEntries(CREATIVE_VARIANT_SLOTS.map(slot => [slot, group.slots[slot]?.content ?? ''])) as Record<CreativeVariantSlot, string>
}

export interface CreativeVariantFinalization {
  kind: CreativeVariantKind
  scopeKey: string
  sourceSlot: CreativeVariantSlot | null
  title: string
  content: string
  finalizedAt: string
}

export interface CreativeVariantGroup {
  mainDraftId?: number | null
  kind: CreativeVariantKind
  scopeKey: string
  slots: Record<CreativeVariantSlot, CreativeVariantEntry>
  finalization: CreativeVariantFinalization | null
}

export interface BookVariantWordStats {
  manuscriptTotalWords: number
  finalizedManuscriptWords: number
  manuscriptChapterCount: number
  finalizedChapterCount: number
  draftSlotTotals: Record<CreativeVariantSlot, number>
  draftSlotChapterCounts: Record<CreativeVariantSlot, number>
  draftAllSlotsTotalWords: number
  draftFinalizedTotalWords: number
}

export function isCreativeVariantKind(value: unknown): value is CreativeVariantKind {
  return value === 'outline' || value === 'blueprint' || value === 'draft'
}

export function isCreativeVariantSlot(value: unknown): value is CreativeVariantSlot {
  return value === 1 || value === 2 || value === 3 || value === 4 || value === 5 || value === 6
}

export function variantKindLabel(kind: CreativeVariantKind): readonly [string, string] {
  switch (kind) {
    case 'outline': return ['大纲', 'Outline']
    case 'blueprint': return ['细纲', 'Blueprint']
    case 'draft': return ['草稿', 'Draft']
  }
}

export function variantSlotLabel(kind: CreativeVariantKind, slot: CreativeVariantSlot, text: (zh: string, en: string) => string): string {
  const [zh, en] = variantKindLabel(kind)
  return text(`${zh}${slot}`, `${en} ${slot}`)
}
