# desktop-ui Spec Delta

## ADDED Requirements

### Requirement: Persistent last active tab across restarts
The desktop application SHALL persist the user's last active top-level workspace tab (`数据概览` vs `请求追踪`) in `settings.json` (defaulting to `数据概览` when `settings.json` is absent or omits the field) and automatically restore that tab on next launch, updating `settings.json` whenever the user switches tabs in the titlebar or navigates into `请求追踪` via an interactive drill-down action.

#### Scenario: Selected workspace tab persists and restores on next launch
- **WHEN** the user switches from `数据概览` to `请求追踪` (via the titlebar tab bar or an overview/detail drill-down) and relaunches the application reading the same `settings.json`
- **THEN** `settings.json` records `请求追踪` (`Requests`) as the last active tab and the new application session opens directly on `请求追踪`

#### Scenario: Legacy settings.json without tab field defaults cleanly to Statistics Overview
- **WHEN** the application loads a `settings.json` created by an earlier version that omits `last_active_tab`
- **THEN** deserialization succeeds without resetting other saved preferences and the initial workspace tab defaults to `数据概览`

## MODIFIED Requirements

### Requirement: Virtualized Request Trace List with stable selection across live updates
The `请求追踪` tab SHALL render a virtualized, sortable, resizable `50,000+`-row list with columns `时间`, `会话` (inline scope badges, no project text), `模型` (source/`⇄` badges; 2nd line `↳ responseModel` / `异族返回` only on `Variant`/`Mismatch`), `状态` (`↻N`), `速度 / TTFT` (inline `[尾]` & TTFT), `未缓存输入`, `缓存读取`, `缓存命中率` (inline anomaly badges), `输出(含思考)` (purple `含思考` header and `<output>/<thinking>`), and `预估费用`, keeping `Matched` rows single-line with `↑`/`↓`/`Enter`/`Esc` navigation.

#### Scenario: Live background refresh preserves selected request row
- **WHEN** the user has selected a specific request row in `请求追踪` and a live file-watcher update prepends newer requests to the snapshot
- **THEN** selection remains anchored to the same request's `event_id` rather than shifting to an unrelated row at the old numeric index

#### Scenario: Ordinary requests render compact single-line rows while routing variants and mismatches expand to two lines
- **WHEN** `请求追踪` displays a `Matched` request (even when `thinking_tokens > 0`, `ttft_ms > 0`, and a cache-anomaly badge is active) alongside a `Variant` or `Mismatch` request
- **THEN** the `Matched` request renders on a single compact line without a second `responseModel` line or project sub-line, while the `Variant` or `Mismatch` request renders at a taller two-line height showing `↳ <responseModel>` (and `异族返回` on `Mismatch`) on line 2 of the `模型` cell

#### Scenario: Output column highlights thinking header and inline thinking share in purple and omits slash when thinking is zero
- **WHEN** `请求追踪` renders the `输出(含思考)` column header, a request with `output_tokens = 100` and `thinking_tokens = 80`, and a request with `output_tokens = 120` and `thinking_tokens = 0`
- **THEN** the header renders `含思考` in the purple thinking color, the first request cell renders `100/80` on a single line with `80` styled in purple and no `思` prefix, and the second request cell renders `120` alone without `/` or a zero thinking count

### Requirement: Slide-over Request Detail Inspector token, context, and timing forensics
Selecting a request (via click or `Enter`) SHALL open a right-side slide-over detail sheet displaying Summary metadata, exact comma-formatted Token Breakdown (`未缓存输入`, `缓存读取`, `缓存写入`, `思考链`, `可见输出`, `总输出`, `总计`) with a visual bar, Context Window usage (`Used / Max` and category tree), and Timing forensics (`TTFT`, `Streaming`, `Total`, `Stream tok/s`, `Whole tok/s`, `展示速度`, and `Buffered Tail Flush` indicator), omitting all zero or unreported metric fields, categories, and empty cards.

#### Scenario: Detail sheet exposes exact unrounded tokens and buffered-tail timing
- **WHEN** the user selects a request row whose generation triggered the buffered-tail guard with positive token, context window, and timing metrics
- **THEN** the right-side detail sheet opens showing exact comma-separated raw token counts, context window utilization, both `Stream tok/s` and `Whole tok/s`, and the `Buffered Tail Flush` indicator

#### Scenario: Zero-value cost, token rows, context categories, timing tiles, and empty cards are omitted
- **WHEN** the user inspects a request with `$0.00` or unknown cost, `cache_write = 0`, `thinking_tokens = 0`, a zero-token context category alongside positive categories, and `ttft_ms = Some(0)` (or inspects an aborted zero-token, untimed request)
- **THEN** `等效费用`, `缓存写入`, `思考链`, the zero-token context category, and `首字延迟 (TTFT)` are omitted while positive sibling metrics remain visible (and completely zero-token or untimed cards are hidden altogether)

### Requirement: Slide-over Request Detail Inspector diagnostics, provenance, and navigation
The slide-over Request Detail Inspector SHALL display routing classification details, cache-anomaly diagnostic explanations, error and retry error messages, session and workspace provenance (`会话标题`, `Conversation ID` with Copy, `Request Event ID` with Copy, `Subagent Type` with one-click `过滤父会话`, `项目` whenever `project_label` is non-empty, `工作区路径` with Copy whenever `workspace_path` is present, `Git 分支` when present, `来源文件` with Copy), and `上一条`/`下一条` request stepping controls.

#### Scenario: User jumps from subagent request detail to parent conversation filter
- **WHEN** the user inspects a subagent request in the slide-over detail sheet and clicks `过滤父会话`
- **THEN** the active filter updates to show the parent cascade/conversation and its associated requests

#### Scenario: Provenance card displays both Project and Workspace Path whenever both are available
- **WHEN** the user inspects a request that has both a non-empty `project_label` (e.g., `work/token-trace`) and a `workspace_path` (e.g., `E:\work\token-trace`)
- **THEN** `会话与工作区溯源` renders both the `项目` row and the copyable `工作区路径` row instead of hiding `项目`
