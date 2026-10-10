# spike #153 机械判定（§4.3 规则序，采数前登记）

数据源：`docs/design/decisions/evidence/spike-idle-read/*.log`；生成器：`spikes/idle-read-interrupt/judge.py`。

## AC-2/3/4 量测数据（N=5；`devfd` = `/dev/fd` 无偏差交叉核对）

| 案 | N | 耗时中位数 (ms) | 比值 /T_idle | ≤1.5× | 服务端侧关闭 | threads Δ | fds(lsof) Δ | devfd Δ | MR-1.6 改动量 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| s1-http | 5 | 2003.4 | 1.002 | ✓ | **是**×5 | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | **73 行** + **0 新增依赖**（走 ureq 公开 API） |
| s1-http-idle60s | 1 | 60003.4 | 1.000 | ✓ | **是**×1 | NA | NA | NA | **73 行** + **0 新增依赖**（走 ureq 公开 API） |
| s1-https | 5 | 2005.5 | 1.003 | ✓ | **是**×5 | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | **73 行** + **0 新增依赖**（走 ureq 公开 API） |
| s2-http | 5 | 2011.3 | 1.006 | ✓ | **否**×5 | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | 71 行 + 0 新增依赖 |
| s3-http | 5 | 2002.4 | 1.001 | ✓ | **是**×5 | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | NA, NA, NA, NA, NA | **91 行** + **新增依赖 `polling`**（且放弃 ureq HTTP/TLS 面） |

## AC-5 机械判定（§4.3 规则序，逐条套用）

| 规则 | 条件 | 命中 | 结论 |
| --- | --- | --- | --- |
| 1 | 同时满足 ≤1.5×T_idle + 服务端侧关闭 + 增量 ≤0 | 无 | 无可用案 ⇒ 转规则 4 |
| 2 | 多案可用 | 否 | —（唯一可用案，无需比较） |
| 3 | **仅 S2** 可用 | 否 | 不适用 |
| 4 | 三案全部不可用 | 否 | 不适用 |
| 5 | S1 在 https 不可用但 http 可用 | 否 | 不适用 |
| 6 | 其余一切情形（含任一量测缺失） | 是 | 提交业主判定 |

### 结论

**提交业主判定**（规则 6）：MR-1.5~MR-1.7 量测缺失（案：s1-http, s1-http-idle60s, s1-https, s3-http）⇒ 依 AC-7「数据缺失即 Fail」，**不得**判「可用」。
