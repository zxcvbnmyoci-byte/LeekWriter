import { RangeSetBuilder, StateEffect, StateField, type Extension } from '@codemirror/state'
import { Decoration, EditorView, ViewPlugin, type DecorationSet, type ViewUpdate } from '@codemirror/view'
import { compileCodexMatcher, type CodexEntry } from '../../shared/codex'

export const setCodexEntriesEffect = StateEffect.define<readonly CodexEntry[]>()

interface CodexState {
  entries: readonly CodexEntry[]
  entryById: ReadonlyMap<string, CodexEntry>
  regex: RegExp | null
  termToEntryId: ReadonlyMap<string, string>
}

function buildCodexState(entries: readonly CodexEntry[]): CodexState {
  const { regex, termToEntryId } = compileCodexMatcher(entries)
  return {
    entries,
    entryById: new Map(entries.map(e => [e.id, e])),
    regex,
    termToEntryId,
  }
}

export const codexEntriesField = StateField.define<CodexState>({
  create: () => buildCodexState([]),
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setCodexEntriesEffect)) {
        return buildCodexState(effect.value)
      }
    }
    return value
  },
})

function buildVisibleCodexDecorations(view: EditorView): DecorationSet {
  const state = view.state.field(codexEntriesField, false)
  if (!state || !state.regex || state.entries.length === 0) return Decoration.none

  const builder = new RangeSetBuilder<Decoration>()
  const pattern = new RegExp(state.regex.source, 'g')

  for (const { from, to } of view.visibleRanges) {
    const slice = view.state.doc.sliceString(from, to)
    pattern.lastIndex = 0
    let match: RegExpExecArray | null
    while ((match = pattern.exec(slice)) !== null) {
      const term = match[0]
      if (!term) {
        pattern.lastIndex += 1
        continue
      }
      const entryId = state.termToEntryId.get(term)
      if (!entryId) continue
      const entry = state.entryById.get(entryId)
      if (!entry) continue
      const start = from + match.index
      const end = start + term.length
      builder.add(
        start,
        end,
        Decoration.mark({
          class: 'cm-codex-term',
          attributes: {
            'data-codex-id': entry.id,
            'data-codex-cat': entry.category,
          },
        }),
      )
    }
  }

  return builder.finish()
}

const codexHighlightPlugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet

    constructor(view: EditorView) {
      this.decorations = buildVisibleCodexDecorations(view)
    }

    update(update: ViewUpdate) {
      const entriesChanged = update.transactions.some(tr =>
        tr.effects.some(e => e.is(setCodexEntriesEffect)),
      )
      if (update.docChanged || update.viewportChanged || entriesChanged) {
        this.decorations = buildVisibleCodexDecorations(update.view)
      }
    }
  },
  {
    decorations: v => v.decorations,
  },
)

/** 正文/细纲编辑器内的 Codex 设定词条淡下划线扩展（仅渲染可见视口范围）。 */
export function codexHighlightExtension(): Extension {
  return [codexEntriesField, codexHighlightPlugin]
}
