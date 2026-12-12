# Velo 匿名统计服务

独立的 Cloudflare Worker，使用 TypeScript、D1 和 Wrangler，沿用仓库的 [MIT 许可证](../LICENSE)。所有 npm 包都是开发依赖。部署这个目录即可，客户端需要自行实现上报。

## 隐私边界

- 公开上报只读取 `Content-Type`，私有查询只读取 `Authorization`。Worker 不访问客户端 IP、User-Agent、Cookie 或设备指纹，不生成用户标识，也不打印请求或异常。
- 主表按 UTC 日期、版本、系统、渲染器、渠道累加，功能表按 UTC 日期、功能累加。两表通过一次 [D1 批量事务](https://developers.cloudflare.com/d1/worker-api/d1-database/) 一起提交或回滚。应用不建事件明细表。
- 默认关闭 [Workers Logs](https://developers.cloudflare.com/workers/observability/logs/workers-logs/)、`workers.dev` 和预览地址。不要为该路由开启请求日志、追踪、请求体采样或日志导出。Cloudflare 作为网络入口仍会处理连接信息，平台安全事件及其留存策略需单独核查。
- 同一维度组合可能只有一次上报。汇总结果仅供持有查询令牌的管理员使用。不要在客户端分发令牌，也不要将令牌放进 URL。

## 本地运行

使用 Node.js 22.19+（建议 24 LTS）和 npm。以下命令使用 PowerShell，从仓库根目录进入子目录后执行。无需登录 Cloudflare，也无需替换占位符。

```powershell
Set-Location telemetry-worker
npm ci
npm run typecheck
npm test
npx wrangler d1 migrations apply DB --local
npm run dev
```

测试使用 Node 内置测试器、Miniflare 和临时 D1，直接执行迁移中的 SQL。本地开发数据库保存在 `.wrangler/`。要测试私有查询，可在启动前创建已被 Git 忽略的 `.dev.vars`，写入 `STATS_API_TOKEN=<仅供本地使用的随机值>`，替换尖括号及其内容。缺少令牌时只有查询接口返回 401。

另开一个终端验证本地服务。示例上报会增加本地计数。

```powershell
$base = "http://127.0.0.1:8787"
Invoke-RestMethod "$base/health"
$body = @{
    v = "0.13.7"
    os = "win11"
    renderer = "software"
    dist = "installer"
    flags = @("everything", "groups", "workbench")
    period = @{ d = 1; w = 1; m = 0; n = 0 }
} | ConvertTo-Json -Compress
(Invoke-WebRequest "$base/v1/pulse" -Method Post -ContentType "application/json" -Body $body).StatusCode
```

## 接口和统计口径

### `POST /v1/pulse`

仅接收 UTF-8 JSON，媒体类型为 `application/json`，允许 `charset` 参数。请求体最多 1024 字节，按流中实际字节计数。不要传查询参数、日期、时间戳或额外字段。

```json
{
  "v": "0.13.7",
  "os": "win11",
  "renderer": "software",
  "dist": "installer",
  "flags": ["everything", "groups", "workbench"],
  "period": { "d": 1, "w": 1, "m": 0, "n": 0 }
}
```

| 字段 | 接受的值 |
| --- | --- |
| `v` | 最长 24 个字符，匹配 `^\d+\.\d+\.\d+([-.][0-9A-Za-z]+)?$`。仅填公开版本号 |
| `os` | `win10`、`win11`、`other` |
| `renderer` | `software`、`femtovg`、`other` |
| `dist` | `installer`、`portable`、`scoop`、`other` |
| `flags` | 可省略。原数组最多 10 项，只能包含 `everything`、`groups`、`workbench`。同一请求内去重，未知值会拒绝整次上报 |
| `period` | 仅含 `d`、`w`、`m`、`n` 四个数字，均为 0 或 1，至少有一个 1 |

客户端可在本地记录已上报的周期，不需要生成标识符。建议在每天首次活跃时上报，按 UTC 日、自然周（周一开始）、自然月的首次活跃情况分别设置 `d`、`w`、`m`，首次使用时设置 `n`。同时满足多个条件时合并到一次请求中。仅在 `d=1` 时附上当天启用的功能列表。

成功提交后返回空响应 204。校验失败返回 400，超限返回 413，内部失败返回 500。错误只含简短代码，如 `{"error":"invalid_pulse"}`。所有接口对未知路径返回 404，对错误方法返回 405 和 `Allow` 响应头。

### `GET /v1/stats?days=30`

通过 HTTPS 发送 `Authorization: Bearer <token>`。使用 [Workers Web Crypto](https://developers.cloudflare.com/workers/runtime-apis/web-crypto/) 对两个令牌的 SHA-256 摘要做常量时间比较。密钥未配置或凭据错误返回 401。`days` 默认为 30，接受 1 至 365 的整数，越界、格式错误或重复传入返回 400。成功响应为 JSON，禁止缓存。

| 字段 | 含义 |
| --- | --- |
| `days`、`from`、`to` | 包含今天在内的最近 N 个 UTC 自然日，两端均包含 |
| `trend` | 按日期升序，每项含 `day`、`dau`、`wau`、`mau`、`new_users`。没有上报的日期省略 |
| `versions`、`os`、`renderers`、`distributions` | 各项分别以 `version`、`os`、`renderer`、`dist` 标识。`count` 是该维度累计 DAU，`share` 是它占全期累计 DAU 的比例（0 到 1）。省略零计数 |
| `features` | 每项含 `feature`、累计触发次数 `count` 和估算采用率 `adoption_rate`。无触发的功能省略 |

例如，某功能在 100 个活跃人天中出现 35 次，采用率为 `0.35`。每次合法上报都会累加去重后的功能，因此该比率依赖客户端遵循每天仅附带一次功能列表的约定。累计 DAU 为零或触发数超过累计 DAU 时，返回 `null`。

趋势里的 `wau`、`mau` 分别是当天收到的周首次、月首次计数。按约定汇总一整个自然周的 `wau` 或自然月的 `mau` 才得到相应周期的活跃估计。服务端无法跨请求去重、识别重试或计算滚动去重人数。重复上报、重装、漏报和伪造数据都会影响结果。

### `GET /health`

返回 200 和 `{"ok":true}`。仅检查 Worker 能否响应，不访问数据库或返回配置。

## 首次部署

1. 在 Cloudflare 账号下准备一个已激活的站点和空闲的子域名，例如 `telemetry.example.com`。不要使用已有 CNAME 的主机名。确认已完成上面的依赖安装和测试，在 `telemetry-worker/` 中登录，核对账号并[创建 D1](https://developers.cloudflare.com/workers/wrangler/commands/d1/)。

   ```powershell
   npx wrangler login
   npx wrangler whoami
   npx wrangler d1 create velo-telemetry --update-config=false
   ```

2. 将创建结果中的 `database_id` 和实际域名写入本机专用的 `wrangler.deploy.toml`。保留仓库模板 `wrangler.toml` 中的占位符。域名只填主机名，不加协议、路径或通配符。

   ```powershell
   $domain = Read-Host "统计服务域名"
   $databaseId = Read-Host "D1 database_id"
   $template = Get-Content -LiteralPath wrangler.toml -Raw
   $template.Replace("{{TELEMETRY_DOMAIN}}", $domain).Replace("{{D1_DATABASE_ID}}", $databaseId) |
       Set-Content -LiteralPath wrangler.deploy.toml -Encoding utf8
   ```

3. 先配置下方 WAF 规则，再执行远程迁移和打包检查，核对绑定为 `DB`。确认后部署。配置中的 `custom_domain = true` 会让 Cloudflare 为[自定义域名](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/) 创建 DNS 记录并签发证书。

   ```powershell
   npx wrangler d1 migrations apply DB --remote --config wrangler.deploy.toml
   npx wrangler deploy --dry-run --config wrangler.deploy.toml
   npx wrangler deploy --config wrangler.deploy.toml
   ```

4. 在密码管理器生成并保存高熵随机令牌（建议 32 个随机字节编码为十六进制）。执行下面的命令，在交互提示中粘贴令牌。首次设置之前查询接口始终拒绝访问。以后用同一命令轮换 [Worker Secret](https://developers.cloudflare.com/workers/configuration/secrets/)。

   ```powershell
   npx wrangler secret put STATS_API_TOKEN --config wrangler.deploy.toml
   ```

5. 在 **Workers & Pages → velo-telemetry → Settings → Domains & Routes** 确认域名生效，再验证健康检查和私有读取。以下查询命令使用 PowerShell 7，输入令牌时不用带 `Bearer` 前缀。

   ```powershell
   Invoke-RestMethod "https://$domain/health"
   $token = Read-Host "STATS_API_TOKEN" -AsSecureString
   Invoke-RestMethod "https://$domain/v1/stats?days=30" -Authentication Bearer -Token $token |
       ConvertTo-Json -Depth 5
   Remove-Variable token
   ```

后续更新先同步模板变更到本机部署配置，执行测试、远程迁移和部署即可。请勿提交部署配置、`.dev.vars`、`.env`、令牌或本地数据库。

## 在 Cloudflare WAF 配置上报限流

1. 在 Cloudflare 控制台选择域名所属站点，进入 **Security → Security rules → Create rule → Rate limiting rules**，规则名可填 `Velo pulse`。
2. 按套餐可用字段设置匹配条件。完整表达式如下，将主机名替换为实际域名。

   ```text
   (http.host eq "telemetry.example.com" and http.request.uri.path eq "/v1/pulse" and http.request.method eq "POST")
   ```

   Pro 可去掉方法条件。Free 可只匹配 `http.request.uri.path eq "/v1/pulse"`，此时同一站点下其他主机的同名路径也会受限。

3. 在 **With the same characteristics** 设置计数方式。支持 Advanced Rate Limiting 时可按 **Host + Path** 分组，移除默认 IP 条件，按接口总流量设阈值。可先从每 10 秒 300 次试起，根据正常峰值调整。该阈值由同一计数范围内的请求共享，过低会误伤正常用户。
4. 若套餐仅提供 IP 计数，Cloudflare 会在边缘使用来源 IP 分组。只有在部署方允许此类平台处理时才使用该模式，可从每 10 秒 10 次试起，注意共享出口的影响。Worker 不读取该信息。若要求限流本身也不使用 IP，请选用支持无 IP 分组的套餐。
5. 在 **When rate exceeds** 填写阈值和窗口，**Then take action** 选 **Block**，**Duration** 可先选 10 秒，点击 **Deploy**。在测试站点用小阈值验证拦截，并确认 `/health` 和 `/v1/stats` 不受该规则影响。不要为排查开启请求明细日志。

阈值仅是起点。边缘限流有传播延迟，不能验证上报来源，也无法保证计数准确。可查阅 [Cloudflare 配置步骤](https://developers.cloudflare.com/waf/rate-limiting-rules/create-zone-dashboard/) 和 [各套餐支持的字段与计数方式](https://developers.cloudflare.com/waf/rate-limiting-rules/)。
