// The UI kit (DESIGN.md Components). Screens compose only these; a new primitive goes here and into the /specimen
// route, in every state, before a screen uses it.

export { default as ActionCard } from "./ActionCard.svelte";
export { default as AgentMark } from "./AgentMark.svelte";
export { default as Backdrop, BACKDROPS, type BackdropName } from "./Backdrop.svelte";
export { default as Badge } from "./Badge.svelte";
export { default as BarChart, type ChartBar } from "./BarChart.svelte";
export { default as Button } from "./Button.svelte";
export { default as Card } from "./Card.svelte";
export { default as ChangeRow } from "./ChangeRow.svelte";
export { default as Checkbox } from "./Checkbox.svelte";
export { default as Chip } from "./Chip.svelte";
export { default as CompanyMark } from "./CompanyMark.svelte";
export { default as Desk } from "./Desk.svelte";
export { default as Empty } from "./Empty.svelte";
export { default as GroupHead } from "./GroupHead.svelte";
export { default as FileDrop } from "./FileDrop.svelte";
export { default as Heatmap, dayKey } from "./Heatmap.svelte";
export { default as Icon } from "./Icon.svelte";
export { default as Input } from "./Input.svelte";
export { default as KeyFooter, type KeyCommand } from "./KeyFooter.svelte";
export { default as Kbd } from "./Kbd.svelte";
export { default as LineTrend, type TrendLine } from "./LineTrend.svelte";
export { default as LinkEdit } from "./LinkEdit.svelte";
export { default as LogoDrop } from "./LogoDrop.svelte";
export { default as Marked } from "./Marked.svelte";
export { default as Menu } from "./Menu.svelte";
export { default as Meter } from "./Meter.svelte";
export { default as MixPicker, type MixCard } from "./MixPicker.svelte";
export { default as Nav } from "./Nav.svelte";
export { default as NavItem } from "./NavItem.svelte";
export { default as PartRow } from "./PartRow.svelte";
export { default as Popover } from "./Popover.svelte";
export { default as PlaceMap } from "./PlaceMap.svelte";
export { default as RankBars, type RankItem } from "./RankBars.svelte";
export type { MapPlace } from "./placemap";
export { default as ReleaseNotes } from "./ReleaseNotes.svelte";
export { default as RouteLine, type RoutePoint } from "./RouteLine.svelte";
export { default as Scatter, type ScatterAxis, type ScatterPoint } from "./Scatter.svelte";
export { default as ScoreBar } from "./ScoreBar.svelte";
export { default as ScoreHeader } from "./ScoreHeader.svelte";
export { default as ScorePill } from "./ScorePill.svelte";
export { default as Segmented } from "./Segmented.svelte";
export { default as SeriesKey } from "./SeriesKey.svelte";
export { default as Sheet } from "./Sheet.svelte";
export { default as Showcase } from "./Showcase.svelte";
export { default as SpeakButton } from "./SpeakButton.svelte";
export { default as Sources, type Source } from "./Sources.svelte";
export { default as StackedBar, segmentStep } from "./StackedBar.svelte";
export { default as StackRows, type StackPart, type StackRow } from "./StackRows.svelte";
export { default as StepKey } from "./StepKey.svelte";
export { default as Steps } from "./Steps.svelte";
export { default as Switch } from "./Switch.svelte";
export { default as Table, sortRows, type TableColumn, type TableSort } from "./Table.svelte";
export { default as Textarea } from "./Textarea.svelte";
export { default as Thinking } from "./Thinking.svelte";
export { default as TimeTrack } from "./TimeTrack.svelte";
export { default as Toaster } from "./Toaster.svelte";
export { default as Toolbar } from "./Toolbar.svelte";
export { default as Tooltip } from "./Tooltip.svelte";
export { default as Tooltips } from "./Tooltips.svelte";
export { default as WhatsNew } from "./WhatsNew.svelte";
export { default as WindowControls } from "./WindowControls.svelte";
export { default as WorkingRing } from "./WorkingRing.svelte";
export {
  tip,
  type TipContent,
  type TipData,
  type TipGroup,
  type TipKey,
  type TipRow,
  type TipTone,
} from "./tip.svelte";
export { dismiss, LIFETIME_WITH_ACTION_MS, toast, type ToastAction, type ToastTone } from "./toast.svelte";
export { exit } from "./motion";
