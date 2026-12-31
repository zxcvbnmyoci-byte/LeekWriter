/**
 * 后端共享领域契约类型（与具体运行时解耦，供渲染进程与 Tauri/Rust IPC 契约共用）。
 */
import type { BlueprintNewCharacterCandidate } from '../blueprint-semantic-contract'
import type { CharacterProposalStageEvidence } from '../character-proposal'
import type { CharacterRole } from '../character-role'
import type { CharacterRosterCharacterState, CharacterRosterSnapshot } from '../character-roster'
import type { DraftSourceDependency } from '../draft-source-dependency'
import type { DraftStatus } from '../draft-status'
import type {
  BlueprintAuthorEditReceipt,
  DirectoryGenerationProgress,
} from '../generation-owner-contract'
import type { PlotOutlineAuthorEdit } from '../plot-outline-contract'
import type { CreativeStrategy } from '../reasoning-types'
import type { WritingLanguage } from '../writing-language'
import type { ExpectedDraftSource } from '../ipc-channels'
import type { MainGenerationRunHandle } from '../../services/generation/generation-runtime'

// ===== Blueprint =====

export interface BlueprintRow {
  chapter_number: number
  title: string
  role: string | null
  purpose: string | null
  key_events: string | null
  characters: string | null
  suspense_hook: string | null
  user_guidance: string | null
  notes: string | null
  notes_updated_at: string | null
  created_at: string
  updated_at: string
}

export interface BlueprintData {
  chapterNumber: number
  title: string
  role: string
  purpose: string
  keyEvents: string
  characters: string[]
  newCharacterCandidates?: BlueprintNewCharacterCandidate[]
  relationshipHints?: unknown
  retainedByFillEmpty?: true
  suspenseHook: string
  userGuidance: string
  notes: string
  notesUpdatedAt: string
}

export type BlueprintRangeCommitMode = 'full' | 'replace-range'

export interface BlueprintRangeCommitRequest {
  authorRecovery?: { sourceHandle: MainGenerationRunHandle; leaseEpoch: string }
  generationRunHandle?: MainGenerationRunHandle
  generationRequestedRange?: { startChapter: number; endChapter: number }
  mode: BlueprintRangeCommitMode
  operationId: string
  startChapter: number
  endChapter: number
  blueprints: BlueprintData[]
}

export interface BlueprintCharacterSyncCompletionReceipt {
  blueprintCommitOperationId: string
  operationId: string
  status: 'committed' | 'already-satisfied' | 'proposal-staged'
  proposalReceipt?: CharacterProposalStageEvidence
  rosterReceipt?: {
    operationId: string
    payloadHash: string
    revision: number
    idempotent: boolean
  }
}

export interface BlueprintCharacterSyncOperation {
  operationId: string
  blueprintCommitOperationId: string
  blueprintCommitPayloadHash: string
  status: 'pending' | 'completed'
  startChapter: number
  endChapter: number
  characterSyncInput: BlueprintData[]
  completionReceipt?: BlueprintCharacterSyncCompletionReceipt
  createdAt: string
  updatedAt: string
  completedAt?: string
}

export interface BlueprintRangeCommitReceipt {
  authorEdit?: BlueprintAuthorEditReceipt
  generationProgress?: DirectoryGenerationProgress
  mode: BlueprintRangeCommitMode
  operationId: string
  payloadHash: string
  idempotent: boolean
  startChapter: number
  endChapter: number
  chapterNumbers: number[]
  snapshot: BlueprintData[]
  characterSyncInput: BlueprintData[]
  characterSyncOperation: BlueprintCharacterSyncOperation
}

// ===== Character =====

export type CharacterStateData = CharacterRosterCharacterState

export interface CharacterData {
  characterId?: string
  name: string
  role: CharacterRole
  gender: string
  age: string
  appearance: string
  personality: string
  background: string
  abilities: string
  motivation: string
  relationships: string
  arc: string
  notes: string
  currentState?: CharacterStateData
}

export interface CharacterRenameData {
  characterId?: string
  originalName: string
  newName: string
}

// ===== Draft =====

export interface DraftMeta {
  id: number
  chapterNumber: number
  chapterTitle?: string
  version: number
  status: DraftStatus
  source: string
  contentId: number
  wordCount: number
  sourceDependencies: DraftSourceDependency[]
  dependenciesStale: boolean
  finalizationId: string | null
  createdAt: string
  updatedAt: string
}

export interface DraftFull extends DraftMeta {
  content: string
}

// ===== Finalization =====

export type PublicationStatus = 'pending' | 'published'

export interface FinalizationCommitInput {
  finalizationId: string
  draftId: number
  chapterNumber: number
  chapterTitle: string
  content: string
  contentHash: string
  contentRevision: number
  targetFileName: string
}

export interface FinalizationRecord {
  finalizationId: string
  draftId: number
  chapterNumber: number
  chapterTitle: string
  contentSnapshot: string
  contentHash: string
  contentRevision: number
  targetFileName: string
  knowledgeDocumentId: string
  publicationStatus: PublicationStatus
  lastError: string
  publishedAt: string | null
}

export interface FinalizedDraftExportSnapshot {
  draftId: number
  chapterNumber: number
  version: number
  title: string
  content: string
  finalizationId: string | null
  contentHash: string
}

export type FinalizedDraftExportAuthorityReceipt = ReadonlyArray<Readonly<{
  draftId: number
  chapterNumber: number
  version: number
  finalizationId: string | null
  contentHash: string
}>>

export interface FinalizationResult {
  success: boolean
  committed: boolean
  finalizationId?: string
  contentHash?: string
  contentRevision?: number
  draftId?: number
  publicationStatus?: PublicationStatus
  error?: string
}

// ===== ProjectCore =====

export interface ProjectCoreRow {
  id: string
  project_name: string
  genre: string
  sub_genre: string
  target_audience: string
  total_chapters: number
  words_per_chapter: number
  writing_language: string
  creative_strategy: string
  narrative_thread_dormant_threshold: number
  plot_structure: string
  narrative_pov: string
  writing_style: string
  reference_works: string
  global_guidance: string
  golden_finger: string
  core_outline: string
  world_setting: string
  protagonist_profile: string
  premise: string
  worldbuilding: string
  characters_arch: string
  synopsis: string
  character_states: string
  created_at: string
  updated_at: string
}

export interface ProjectCoreData {
  projectName: string
  genre: string
  subGenre: string
  targetAudience: string
  totalChapters: number
  wordsPerChapter: number
  writingLanguage: WritingLanguage
  creativeStrategy: CreativeStrategy
  narrativeThreadDormantChapterThreshold: number
  plotStructure: string
  narrativePov: string
  writingStyle: string
  referenceWorks: string
  globalGuidance: string
  goldenFinger: string
  coreOutline: string
  worldSetting: string
  protagonistProfile: string
  premise: string
  worldbuilding: string
  charactersArch: string
  synopsis: string
  characterStates: string
}

export type ProjectCoreSynopsisExpected = Pick<
  ProjectCoreData,
  | 'synopsis'
  | 'premise'
  | 'charactersArch'
  | 'worldbuilding'
  | 'genre'
  | 'totalChapters'
  | 'wordsPerChapter'
  | 'writingLanguage'
  | 'plotStructure'
  | 'narrativePov'
  | 'globalGuidance'
>

export interface ProjectCoreSynopsisCommitRequest {
  synopsis: string
  expected: ProjectCoreSynopsisExpected
  generationRunHandle?: MainGenerationRunHandle
  authorRecovery?: PlotOutlineAuthorEdit
}

// ===== PostProcess =====

export interface PostProcessRunData {
  id: string
  triggerSourceType: string
  triggerSourceId: string
  sourceLabel: string
  allCriticalPassed: boolean
  createdAt: string
  updatedAt: string
}

export interface PostProcessStepData {
  id: number
  runId: string
  stepKey: string
  label: string
  critical: boolean
  ok: boolean
  errorMsg: string
  attemptCount: number
  completedAt: string
  lastAttemptAt: string
}

// ===== Review & Revision =====

export interface ReviewMeta {
  id: number
  baseDraftId: number
  reviewIndex: number
  contentId: number
  createdAt: string
}

export interface ReviewFull extends ReviewMeta {
  content: string
  sourceDraft: ExpectedDraftSource | null
}

export interface RevisionMeta {
  id: number
  baseDraftId: number
  revisionIndex: number
  revisionType: string
  status: string
  mergedToDraftId: number | null
  userPrompt: string
  reviewSourceId: number | null
  contentId: number
  wordCount: number
  createdAt: string
  updatedAt: string
  recheckOnMerge?: true
}

export interface RevisionFull extends RevisionMeta {
  content: string
  sourceDraft: ExpectedDraftSource | null
}

export interface MergeRevisionRequest {
  revisionId: number
  targetDraftId: number
  expectedDraftContent: string
  mergedContent: string
  wordCount: number
}

export interface MergeRevisionReceipt {
  revisionId: number
  targetDraftId: number
  status: 'revised'
  wordCount: number
  idempotent: boolean
  chapterNumber: number
  version: number
  reviewCycle?: {
    cycleId: string
    mergedHash: string
    disposition: 'required' | 'not-required' | 'completed'
  }
}

// ===== Legacy Roster Source =====

export interface LegacyRosterSource {
  snapshot: CharacterRosterSnapshot
  rawLegacy: string
  legacyHash: string
  identityRevision: number
  activeIds: string[]
  factsHash: string
  genre: string
  writingLanguage: WritingLanguage
}

export interface AdoptLegacyCardsRequest {
  operationId: string
  expectedRevision: number
  expectedLegacyHash: string
  expectedIdentityRevision: number
  expectedFactsHash: string
}

export interface AdoptLegacyCardsReceipt {
  success: true
  operationId: string
  snapshot: CharacterRosterSnapshot
  activeIds: string[]
}
