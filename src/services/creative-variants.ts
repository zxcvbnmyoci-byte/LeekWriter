import { ipc } from './ipc-client'
import type {
  BookVariantWordStats,
  CreativeVariantEntry,
  CreativeVariantFinalization,
  CreativeVariantGroup,
  CreativeVariantKind,
  CreativeVariantSlot,
} from '../shared/creative-variants'
import type { ProjectSessionContext } from '../shared/ipc-channels'

export const VARIANT_STATS_EVENT = 'leekwriter:variant-stats-changed'

export function notifyVariantStatsChanged(): void {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent(VARIANT_STATS_EVENT))
  }
}

export async function loadBookVariantWordStats(
  session: ProjectSessionContext,
): Promise<BookVariantWordStats> {
  return ipc.invokeWithProjectSession(
    session,
    'db:creative-variants-stats',
    session.projectPath,
  )
}

export async function loadCreativeVariants(
  session: ProjectSessionContext,
  kind: CreativeVariantKind,
  scopeKey: string,
): Promise<CreativeVariantGroup> {
  return ipc.invokeWithProjectSession(
    session,
    'db:creative-variants-get',
    kind,
    scopeKey,
    session.projectPath,
  )
}

export async function saveCreativeVariant(
  session: ProjectSessionContext,
  params: {
    kind: CreativeVariantKind
    scopeKey: string
    slot: CreativeVariantSlot
    title?: string
    content: string
  },
): Promise<CreativeVariantEntry> {
  const result = await ipc.invokeWithProjectSession(
    session,
    'db:creative-variant-save',
    params,
    session.projectPath,
  )
  return result.entry
}

export async function finalizeCreativeVariant(
  session: ProjectSessionContext,
  params: {
    kind: CreativeVariantKind
    scopeKey: string
    sourceSlot: CreativeVariantSlot | null
    title?: string
    content: string
  },
): Promise<CreativeVariantFinalization> {
  const result = await ipc.invokeWithProjectSession(
    session,
    'db:creative-variant-finalize',
    params,
    session.projectPath,
  )
  return result.finalization
}
