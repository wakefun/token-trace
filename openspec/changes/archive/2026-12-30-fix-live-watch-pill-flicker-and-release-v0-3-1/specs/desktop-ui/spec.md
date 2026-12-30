# desktop-ui Spec Delta

## MODIFIED Requirements

### Requirement: Global filter bar, live watcher status, and removable cross-filter chips
The top bar and filter bar SHALL synchronize filters across all tabs for time range (`今日`, `24小时`, `昨日`, `7天`, `30天`, `全部`), scope (`全部`, `主会话`, `子代理`, `上下文压缩`, `错误/重试`, `缓存异常`, `路由异动`), Model, Project/Workspace, and keyword search, rendering a manual Refresh button, removable Cross-Filter Chips, and a live watch pill that stays steady green (`实时监听中` / `监听中`) across background updates and shows `索引中` only on initial startup or explicit cache reset.

#### Scenario: Removing a cross-filter chip updates both Overview and Requests
- **WHEN** multiple filters are active (e.g., `7天`, model `Gemini Neon (XHigh)`, and project `token-trace`) and the user clicks remove on the model chip
- **THEN** the model constraint clears immediately while preserving `7天` and `token-trace` across both `数据概览` and `请求追踪`

#### Scenario: Live watch status pill stays steady green without flicker or layout jitter during background updates
- **WHEN** the initial analytics snapshot has been loaded with active directory watching (`实时监听中` / `监听中`) and background live-watch updates or routine manual refreshes deliver new snapshots
- **THEN** the titlebar status pill remains continuously green with unchanged label text and horizontal bounds (never flashing amber `索引中...` or `索引中 X/Y`) while updating the displayed analytics data and scan-statistics tooltip in place

#### Scenario: Initial startup and explicit cache reset display foreground indexing progress
- **WHEN** the application is performing its initial startup scan before the first snapshot arrives, or the user explicitly triggers a local index cache reset and full rebuild in Settings
- **THEN** the titlebar status pill displays amber `索引中` progress (with Empty State 1 `正在索引本地遥测数据` shown prior to the first snapshot) and transitions cleanly back to steady green `实时监听中` / `监听中` once the rebuilt snapshot is applied
