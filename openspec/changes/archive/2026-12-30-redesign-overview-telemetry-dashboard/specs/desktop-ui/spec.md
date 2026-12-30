# desktop-ui Specification (Delta)

## MODIFIED Requirements

### Requirement: Global filter bar, live watcher status, and removable cross-filter chips
The top bar and filter bar SHALL synchronize filters across all tabs for time range (`今日`, `24小时`, `昨日`, `7天`, `30天`, `全部`), scope (`全部`, `主会话`, `子代理`, `上下文压缩`, `错误/重试`, `缓存异常`, `路由异动`, `尾部刷出`), Model, Project/Workspace, and keyword search, rendering a manual Refresh button, removable Cross-Filter Chips, and a live watch pill that stays steady green (`实时监听中` / `监听中`) across background updates and shows `索引中` only on initial startup or explicit cache reset.

#### Scenario: Removing a cross-filter chip updates both Overview and Requests
- **WHEN** multiple filters are active (e.g., `7天`, model `Gemini Neon (XHigh)`, and project `token-trace`) and the user clicks remove on the model chip
- **THEN** the model constraint clears immediately while preserving `7天` and `token-trace` across both `数据概览` and `请求追踪`

#### Scenario: Live watch status pill stays steady green without flicker or layout jitter during background updates
- **WHEN** the initial analytics snapshot has been loaded with active directory watching (`实时监听中` / `监听中`) and background live-watch updates or routine manual refreshes deliver new snapshots
- **THEN** the titlebar status pill remains continuously green with unchanged label text and horizontal bounds (never flashing amber `索引中...` or `索引中 X/Y`) while updating the displayed analytics data and scan-statistics tooltip in place

#### Scenario: Initial startup and explicit cache reset display foreground indexing progress
- **WHEN** the application is performing its initial startup scan before the first snapshot arrives, or the user explicitly triggers a local index cache reset and full rebuild in Settings
- **THEN** the titlebar status pill displays amber `索引中` progress (with Empty State 1 `正在索引本地遥测数据` shown prior to the first snapshot) and transitions cleanly back to steady green `实时监听中` / `监听中` once the rebuilt snapshot is applied

#### Scenario: Selecting Buffered-Tail scope filters buffered-tail requests with removable chip
- **WHEN** the user filters by `尾部刷出` from the global filter bar, Command Palette, or `数据概览` diagnostic pulse bar
- **THEN** both `数据概览` and `请求追踪` scope immediately to requests flagged with buffered-tail generation and display a removable `范围: 尾部刷出` cross-filter chip

### Requirement: Statistics Overview KPI cards, sparklines, and token composition bar
The `数据概览` tab SHALL display four orbital-accented KPI cards each with an interactive 32-bucket sparkline (`请求次数` with success/error/retry counts, `累计 Token` with input/output split and cache hit rate, `生成速度 & TTFT` with Avg/Peak `tok/s` and `P50`/`P90` TTFT, and `预估等效费用 & 缓存节省` with active session/subagent counts) plus a hover-interactive stacked Token Composition bar (`缓存读取`, `未缓存输入`, `思考 Token`, `可见输出`).

#### Scenario: Overview reflects exact token composition proportions
- **WHEN** the filtered dataset includes cached input, uncached input, thinking tokens, and visible response tokens
- **THEN** the stacked Token Composition bar renders four proportional segments whose sum equals `100%` of `total_tokens` without double-counting thinking tokens

#### Scenario: Hovering a KPI 32-bucket sparkline previews bucket metrics without layout shift
- **WHEN** the user moves the pointer across any of the four KPI 32-bucket sparklines
- **THEN** the sparkline highlights the hovered bucket with a tracking marker and displays that slice's formatted metric value and local time window without shifting card height or surrounding layout

#### Scenario: Hovering a Token Composition segment or legend item highlights share and exact counts
- **WHEN** the user hovers over a segment of the stacked Token Composition bar or its corresponding legend item (`缓存读取`, `未缓存输入`, `思考 Token`, or `可见输出`)
- **THEN** the active segment highlights smoothly (settling immediately when zero-motion is active) and a detail readout displays the segment's exact comma-separated token count, compact unit value, and percentage share of `total_tokens`

### Requirement: Interactive time-series trend, 371-cell heatmap, and model health timeline
The `数据概览` tab SHALL render an interactive trend chart (with moving-average curve, peak marker, and crosshair tooltips) and 371-cell activity heatmap (with active-days, streak, and peak-day vitals plus 5-step legend) supporting `Token` / `请求` / `费用` switching and click drill-down, alongside an interactive 32-slice Model Health Timeline supporting slice hover tooltips and model/time-slice click filtering.

#### Scenario: Hovering and clicking an activity cell drills down into that time slice
- **WHEN** the user hovers over a bucket on the trend chart or 371-cell heatmap and clicks it
- **THEN** a tooltip previews the bucket's local date/time and metrics on hover, and clicking applies a cross-filter chip scoping the view to that period

#### Scenario: Trend chart renders moving average overlay, peak marker, and multi-metric hover readout
- **WHEN** `数据概览` renders a multi-bucket time-series trend chart and the user hovers a bucket
- **THEN** the chart renders gradient bars overlaid with a smooth moving-average curve and a peak-bucket marker, while hovering draws a vertical crosshair and multi-metric tooltip showing local period, exact metric values, share of window total/peak, and a click-to-drill-down hint

#### Scenario: Daily activity heatmap header displays active days, streak, and peak day vitals
- **WHEN** `数据概览` renders the 371-cell local daily activity heatmap
- **THEN** the heatmap header displays computed `活跃天数`, `连续活跃` (current and max streak), and `单日峰值` summary metrics alongside the 5-step `少 → 多` intensity legend, and highlights hovered or selected day cells with a crisp ring

#### Scenario: Hovering and clicking the 32-slice Model Health Timeline inspects slices and applies dual filters
- **WHEN** the user hovers a slice on a model's 32-slice health timeline, clicks a model label, or clicks a specific slice
- **THEN** hovering displays a tooltip with that slice's local time range, request count, success/error counts, and slice success rate `%`; clicking the model label filters by that model; and clicking a slice applies both that model filter and that slice's time-window cross-filter

### Requirement: Model share, project usage cards, and expandable routing-variant table
The `数据概览` tab SHALL present Model Share and Project/Workspace cards (with `parent/name` labels, proportion micro-bars, hoverable 28-bucket project micro-heatmaps, and cross-filter navigation) and a Model Statistics Breakdown Table (`模型`, `请求数`, `总 Token`, `缓存命中率`, `预估费用`, `平均 TTFT`, `平均速度`, `峰值速度`) with inline share/cache micro-bars, variant expand badges, and tree-guided `↳ responseModel` sub-rows.

#### Scenario: Expanding a model row reveals actual `responseModel` variant metrics
- **WHEN** a requested model row in the Model Statistics Breakdown Table has routed across multiple `responseModel` variants and the user clicks to expand it
- **THEN** indented `↳ <responseModel>` child rows appear underneath displaying each variant's exact request count, token total, cache hit rate, TTFT, and throughput

#### Scenario: Hovering a 28-bucket project micro-heatmap previews slice activity
- **WHEN** the user hovers over a bucket in a project row's 28-bucket activity micro-heatmap
- **THEN** the hovered bucket highlights and displays a tooltip with that slice's local time window and token activity while preserving click-to-cross-filter navigation on the project row

#### Scenario: Breakdown table renders inline micro-bars, variant expand pill, and tree-guided child rows
- **WHEN** the Model Statistics Breakdown Table renders models with routing variants and the user expands a multi-variant row
- **THEN** parent rows display inline proportion/cache micro-bars and a variant-count expand/collapse pill badge, and expanded `↳ <responseModel>` child rows render with an accented tree guide line and click-to-filter navigation into `请求追踪`

## ADDED Requirements

### Requirement: Actionable Telemetry Anomaly Pulse diagnostic bar
The `数据概览` tab SHALL display a live diagnostic pulse bar summarizing actionable anomalies in the active filtered dataset—Errors/Retries (`错误/重试`), Cache Anomalies (`缓存异常`), Routing Changes (`路由异动`), and non-zero Buffered-Tail Flushes (`尾部刷出`)—as clickable capsules that jump directly into `请求追踪` scoped to the corresponding filter while persisting `last_active_tab`, or displaying a steady green health badge (`遥测链路健康 · 无异常告警`) when all anomaly counts are zero.

#### Scenario: Clicking an anomaly diagnostic capsule jumps to Request Trace with matching scope filter
- **WHEN** the active filtered dataset contains one or more errors/retries, cache anomalies, routing changes, or buffered-tail flushes and the user clicks the corresponding diagnostic capsule in the pulse bar
- **THEN** the workspace switches immediately to `请求追踪`, applies the matching scope filter (`错误/重试`, `缓存异常`, `路由异动`, or `尾部刷出`) with a removable cross-filter chip, and persists `请求追踪` as `last_active_tab` in `settings.json`

#### Scenario: Zero-anomaly slice displays calm green steady-health badge
- **WHEN** all four anomaly counts (`错误/重试`, `缓存异常`, `路由异动`, and `尾部刷出`) in the active filtered dataset are zero
- **THEN** the diagnostic pulse bar renders the steady green health badge `遥测链路健康 · 无异常告警` without displaying zero-count warning buttons
