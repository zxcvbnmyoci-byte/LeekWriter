import { useId } from 'react'
import type { NovelConfig } from '../../../shared/ipc-channels'
import { countDraftUnits } from '../../../shared/draft-units'
import {
  DEFAULT_NARRATIVE_THREAD_DORMANT_THRESHOLD,
  MAX_NARRATIVE_THREAD_DORMANT_THRESHOLD,
  MIN_NARRATIVE_THREAD_DORMANT_THRESHOLD,
  resolveNarrativeThreadDormantThreshold,
} from '../../../shared/narrative-thread'
import { resolveWritingLanguage, type WritingLanguage } from '../../../shared/writing-language'
import { aiSourceOf, configText } from '../../../shared/novel-config-ai-sources'
import { useLocaleStore } from '../../../stores/locale-store'
import { useProjectStore } from '../../../stores/project-store'
import { AUDIENCE_EN, GENRE_EN } from '../../editor/novel-config-labels'
import { NOVEL_GENRES, novelConfigSessionKey, useNovelConfigForm } from '../../editor/use-novel-config-form'
import { Button } from '../../ui/Button'
import { commandLabel } from '../shortcut-keys'
import { LENGTH_PRESETS, POV_OPTIONS, SHEET_FIELDS, STRUCTURE_OPTIONS, type SheetField } from './setup-fields'
import { pluralEn } from '../../../shared/plural-en'

type Form = ReturnType<typeof useNovelConfigForm>

export default function StageSetup({ projectKey }: { projectKey: string }) {
  const currentProject = useProjectStore(s => s.currentProject)
  return <SetupSession key={novelConfigSessionKey(currentProject, projectKey)} projectKey={projectKey} />
}

/** 数字框允许暂时为空，失焦时回退到默认值。 */
function NumberInput({ id, value, fallback, min, max, label, onChange }: {
  id?: string
  value: number | ''
  fallback: number
  min: number
  max?: number
  label: string
  onChange: (value: number | '') => void
}) {
  return (
    <input
      id={id}
      className="stage-setup-num-input"
      type="number"
      inputMode="numeric"
      min={min}
      max={max}
      aria-label={label}
      value={value}
      onChange={event => onChange(event.target.value === '' ? '' : Number.parseInt(event.target.value, 10))}
      onBlur={() => { if (!Number.isSafeInteger(value) || Number(value) < min) onChange(fallback) }}
    />
  )
}

function SheetRow({ field, config, form }: { field: SheetField; config: NovelConfig; form: Form }) {
  const text = useLocaleStore(s => s.text)
  const controlId = useId()
  const descId = useId()
  const name = text(...field.name)
  const empty = !configText(config[field.id]).trim()
  const source = useProjectStore(s => aiSourceOf(config, s.currentProject?.aiSources, field.id))
  return (
    <div className="stage-setup-row" data-empty={empty || undefined}>
      <div className="stage-setup-row-side">
        <label className="stage-setup-row-name" htmlFor={controlId}>{name}</label>
        {source && <span className="stage-setup-mark" data-ai data-mark={source}>
          {source === 'expanded' ? text('AI 扩写', 'AI expanded') : text('AI 填写', 'AI drafted')}
        </span>}
      </div>
      <div className="stage-setup-row-main">
        <textarea id={controlId} className="stage-setup-row-input" rows={1} value={configText(config[field.id])}
          placeholder={text(...field.placeholder)} aria-describedby={descId} onChange={event => form.update(field.id, event.target.value)} />
        <p id={descId} className="stage-setup-row-desc">{text(...field.desc)}</p>
      </div>
    </div>
  )
}

/** 下拉的值不在选项里（旧数据或坏数据）时，把原值作为一项留着，不悄悄显示成第一项。 */
function OptionSelect<V extends string>({ id, value, options, onChange }: {
  id: string
  value: unknown
  options: readonly (readonly [V, readonly [string, string]])[]
  onChange: (value: V) => void
}) {
  const text = useLocaleStore(s => s.text)
  const current = configText(value) || options[0][0]
  return (
    <select id={id} className="stage-select" value={current} onChange={event => onChange(event.target.value as V)}>
      {!options.some(([option]) => option === current) && <option value={current}>{current}</option>}
      {options.map(([option, label]) => <option key={option} value={option}>{text(...label)}</option>)}
    </select>
  )
}

function SetupSession({ projectKey }: { projectKey: string }) {
  const text = useLocaleStore(s => s.text)
  const form = useNovelConfigForm(projectKey)
  const baseId = useId()
  const lengthId = useId()

  const { config } = form
  if (!config) {
    return (
      <div className="stage-setup stage-setup--empty">
        <p className="stage-setup-lede">{form.projectMatches
          ? text('正在读取设定…', 'Loading setup…')
          : text('这个标签属于另一部作品，切回那部作品后再继续。', 'This tab belongs to another book. Switch back to it to continue.')}</p>
      </div>
    )
  }

  const premiseDoc = configText(config.premise)
  const worldDoc = configText(config.worldbuilding)
  const lengthPreset = config.lengthPreset ?? LENGTH_PRESETS.find(
    item => item.chapters === config.totalChapters && item.words === config.wordsPerChapter,
  )?.key ?? 'custom'
  const totalWords = config.totalChapters * config.wordsPerChapter
  const script = lengthPreset === 'script'
  function updateLength(key: 'totalChapters' | 'wordsPerChapter', value: number | '') {
    form.update(key, value as number)
    if (!script) form.update('lengthPreset', 'custom')
  }
  const outline = configText(config.coreOutline)
  const threshold = resolveNarrativeThreadDormantThreshold(config.narrativeThreadDormantChapterThreshold)

  const genre = configText(config.genre)
  const audience = configText(config.targetAudience)
  return (
    <div className="stage-setup">
      <div className="stage-setup-scroll">
        <div className="stage-setup-inner">
          <header className="stage-setup-head">
            <h1 className="stage-setup-title">{text('作品设定', 'Book setup')}</h1>
            <p className="stage-setup-lede">{text(
              '所有设定都可留空。你可以直接开始写作，也可以让 Agent 补充，随时回来修改。',
              'Everything is optional. Start writing now or ask your Agent to fill in the details later.',
            )}</p>
          </header>

          <section className="stage-setup-basics" aria-label={text('基本设定', 'Basics')}>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={lengthId}>{text('篇幅', 'Length')}</label>
              <select id={lengthId} className="stage-select" value={lengthPreset}
                onChange={event => {
                  const preset = LENGTH_PRESETS.find(item => item.key === event.target.value)
                  form.update('lengthPreset', preset?.key ?? 'custom')
                  if (preset) {
                    form.update('totalChapters', preset.chapters)
                    form.update('wordsPerChapter', preset.words)
                  }
                }}>
                {LENGTH_PRESETS.map(item => <option key={item.key} value={item.key}>{text(item.label[0], item.label[1])}</option>)}
                <option value="custom">{text('自定义', 'Custom')}</option>
              </select>
            </div>
            <div className="stage-setup-field stage-setup-target-field">
              <span className="stage-setup-label" id={`${lengthId}-target`}>{text('篇幅目标', 'Length target')}</span>
              <div className="stage-setup-target" role="group" aria-labelledby={`${lengthId}-target`}>
                <div className="stage-setup-length">
                  <NumberInput value={config.totalChapters} fallback={100} min={1} label={script ? text('总集数', 'Episodes') : text('总章数', 'Total chapters')}
                    onChange={value => updateLength('totalChapters', value)} />
                  <span>{script ? text('集 · 每集约', 'ep. ·') : text('章 · 每章约', 'ch. ·')}</span>
                  <NumberInput value={config.wordsPerChapter} fallback={3000} min={1} label={script ? text('每集字数', 'Words per episode') : text('每章字数', 'Words per chapter')}
                    onChange={value => updateLength('wordsPerChapter', value)} />
                  <span>{text('字', 'words')}</span>
                </div>
                <span className="stage-setup-target-total pi-num-ui">{text(
                  `预计共 ${totalWords.toLocaleString()} 字`,
                  `About ${totalWords.toLocaleString()} ${pluralEn(totalWords, 'word')}`,
                )}</span>
              </div>
            </div>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-genre`}>{text('类型', 'Genre')}</label>
              <select id={`${baseId}-genre`} className="stage-select" data-placeholder={!genre || undefined} value={genre}
                onChange={event => form.update('genre', event.target.value)}>
                <option value="">{text('请选择', 'Choose')}</option>
                {genre && !NOVEL_GENRES.includes(genre) && <option value={genre}>{genre}</option>}
                {NOVEL_GENRES.map(value => <option key={value} value={value}>{text(value, GENRE_EN[value] ?? value)}</option>)}
              </select>
            </div>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-audience`}>{text('目标读者', 'Target readers')}</label>
              <select id={`${baseId}-audience`} className="stage-select" data-placeholder={!audience || undefined} value={audience}
                onChange={event => form.update('targetAudience', event.target.value)}>
                <option value="">{text('请选择', 'Choose')}</option>
                {audience && !Object.hasOwn(AUDIENCE_EN, audience) && <option value={audience}>{audience}</option>}
                {Object.entries(AUDIENCE_EN).map(([value, labelEn]) => <option key={value} value={value}>{text(value, labelEn)}</option>)}
              </select>
            </div>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-sub`}>{text('细分类型', 'Subgenre')}</label>
              <input id={`${baseId}-sub`} className="pi-input" value={configText(config.subGenre)}
                placeholder={text('如：修仙/重生/末世', 'e.g. cultivation / rebirth')} onChange={event => form.update('subGenre', event.target.value)} />
            </div>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-pov`}>{text('叙事视角', 'Point of view')}</label>
              <OptionSelect id={`${baseId}-pov`} value={config.narrativePOV} options={POV_OPTIONS} onChange={value => form.update('narrativePOV', value)} />
            </div>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-structure`}>{text('故事结构', 'Story structure')}</label>
              <OptionSelect id={`${baseId}-structure`} value={config.plotStructure} options={STRUCTURE_OPTIONS} onChange={value => form.update('plotStructure', value)} />
            </div>
            <div className="stage-setup-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-language`}>{text('写作语言', 'Writing language')}</label>
              <select id={`${baseId}-language`} className="stage-select" value={resolveWritingLanguage(config.writingLanguage)}
                onChange={event => form.update('writingLanguage', event.target.value as WritingLanguage)}>
                <option value="zh-CN">{text('简体中文', 'Simplified Chinese')}</option>
                <option value="zh-TW">{text('繁體中文', 'Traditional Chinese')}</option>
                <option value="en-US">English</option>
              </select>
            </div>
            <div className="stage-setup-field stage-setup-thread-field">
              <label className="stage-setup-label" htmlFor={`${baseId}-thread`}>{text('伏笔沉寂提醒', 'Dormant thread reminder')}</label>
              <div className="stage-setup-thread-row">
                <div className="stage-setup-length">
                  <NumberInput id={`${baseId}-thread`} value={config.narrativeThreadDormantChapterThreshold as unknown === '' ? '' : threshold}
                    fallback={DEFAULT_NARRATIVE_THREAD_DORMANT_THRESHOLD} min={MIN_NARRATIVE_THREAD_DORMANT_THRESHOLD} max={MAX_NARRATIVE_THREAD_DORMANT_THRESHOLD}
                    label={text('伏笔沉寂提醒（章）', 'Dormant thread reminder (chapters)')}
                    onChange={value => form.update('narrativeThreadDormantChapterThreshold', (value === '' ? '' : resolveNarrativeThreadDormantThreshold(value)) as number)} />
                  <span>{text('章没推进就提醒', 'chapters idle')}</span>
                </div>
                <p className="stage-setup-field-note">{text(
                  `在伏笔安排页标出。默认 ${DEFAULT_NARRATIVE_THREAD_DORMANT_THRESHOLD} 章，只影响这部作品。`,
                  `Flagged on the foreshadowing page. Default ${DEFAULT_NARRATIVE_THREAD_DORMANT_THRESHOLD}; this book only.`,
                )}</p>
              </div>
            </div>
          </section>

          <section className="stage-setup-sheet" aria-labelledby={`${baseId}-sheet`}>
            <div className="stage-setup-sheet-head">
              <h2 id={`${baseId}-sheet`} className="stage-setup-sheet-title">{text('设定细则', 'Details')}</h2>
            </div>
            {SHEET_FIELDS.map(field => <SheetRow key={field.id} field={field} config={config} form={form} />)}
          </section>

          <section className="stage-setup-sheet" aria-labelledby={`${baseId}-arch-docs`}>
            <div className="stage-setup-sheet-head">
              <h2 id={`${baseId}-arch-docs`} className="stage-setup-sheet-title">{text('故事前提与世界观详设', 'Story Premise & Worldbuilding')}</h2>
            </div>
            <div className="stage-setup-row" data-empty={!premiseDoc.trim() || undefined}>
              <div className="stage-setup-row-side">
                <label className="stage-setup-row-name" htmlFor={`${baseId}-premise-doc`}>{text('故事前提', 'Story premise')}</label>
                {premiseDoc.trim() && <span className="stage-setup-mark">{text(`${countDraftUnits(premiseDoc)} 字`, `${countDraftUnits(premiseDoc)}w`)}</span>}
              </div>
              <div className="stage-setup-row-main">
                <textarea
                  id={`${baseId}-premise-doc`}
                  className="stage-setup-row-input"
                  rows={5}
                  value={premiseDoc}
                  placeholder={text('故事钩子、核心冲突链、主角优势与悬念骨架…', 'Story hook, core conflict chain, protagonist edge and suspense frame…')}
                  onChange={event => form.update('premise', event.target.value)}
                />
              </div>
            </div>
            <div className="stage-setup-row" data-empty={!worldDoc.trim() || undefined}>
              <div className="stage-setup-row-side">
                <label className="stage-setup-row-name" htmlFor={`${baseId}-world-doc`}>{text('世界观详设', 'Worldbuilding document')}</label>
                {worldDoc.trim() && <span className="stage-setup-mark">{text(`${countDraftUnits(worldDoc)} 字`, `${countDraftUnits(worldDoc)}w`)}</span>}
              </div>
              <div className="stage-setup-row-main">
                <textarea
                  id={`${baseId}-world-doc`}
                  className="stage-setup-row-input"
                  rows={6}
                  value={worldDoc}
                  placeholder={text('核心规则、势力分布、社会结构与深层危机…', 'Core rules, factions, social structure and deeper conflicts…')}
                  onChange={event => form.update('worldbuilding', event.target.value)}
                />
              </div>
            </div>
          </section>

          <section className="stage-setup-outline">
            <div className="stage-setup-outline-head">
              <label className="stage-setup-label" htmlFor={baseId}>{text('核心大纲', 'Core outline')}</label>
            </div>
            <textarea
              id={baseId}
              className="stage-setup-outline-input"
              value={outline}
              placeholder={text('谁，在哪里，想要什么，又被什么挡住了路。', 'Who, where, what they want, and what stands in the way.')}
              onChange={event => form.update('coreOutline', event.target.value)}
            />
            <div className="stage-setup-outline-foot">
              <span>{text('用一两段话概括这个故事的主线与核心冲突。', 'Summarize the story arc and core conflict in a paragraph or two.')}</span>
              <span className="pi-num-ui">{text(`${countDraftUnits(outline)} 字`, `${countDraftUnits(outline)} ${pluralEn(countDraftUnits(outline), 'word')}`)}</span>
            </div>
          </section>
        </div>
      </div>

      {(form.dirty || form.saving || form.saveOutcome === 'failed') && (
        <footer className="stage-setup-foot">
          {form.saveOutcome === 'failed' && (
            <span className="stage-setup-hint" role="alert">{text('没能保存。设定还在这一页，没有丢，可以再保存一次。', 'Could not save. Your setup is still on this page. Try saving again.')}</span>
          )}
          <Button variant="text" disabled={form.saving} onClick={() => void form.save()}>
            {form.saving ? text('正在保存…', 'Saving…') : text('保存', 'Save')}<kbd>{commandLabel('s')}</kbd>
          </Button>
        </footer>
      )}
    </div>
  )
}
