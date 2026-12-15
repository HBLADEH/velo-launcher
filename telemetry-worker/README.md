# Velo 匿名统计服务

独立的 Cloudflare Worker，使用 TypeScript、D1 和 Wrangler，沿用仓库的 [MIT 许可证](../LICENSE)。包含匿名心跳、私有查询和浏览器统计后台。Worker 使用 [jose](JOSE-LICENSE.md) 验证 Access 签名，其余 npm 包为开发依赖。

## 查看统计

打开统计域名的 **`/admin`**。启用 Cloudflare Access 后，用获准的邮箱验证身份，进入页面即可查看统计。浏览器刷新沿用 Access 会话，「退出」会清空页面并转到 [Access 注销入口](https://developers.cloudflare.com/cloudflare-one/access-controls/access-settings/session-management/)。

尚未配置 Access 时，登录页公开可见，输入部署时保存的 `STATS_API_TOKEN` 原值即可查询，无需加 `Bearer`。这种模式只在页面内存中保留密钥，刷新、离开或退出后需要重新输入。

- 选择今日活跃、本周活跃、本月活跃或今日新增即可切换图表。悬停、点按或通过左右方向键读取数据。在图上点选日期后可跳转至对应明细，键盘可按 Enter。四个概览数字始终反映当前周期，比较值为昨日、上周同一星期几或上月同一天（超出时取月末）截至当天结束的累计值。
- 近 7、30、90、365 天控制趋势、分布、采用率和每日明细。日历周期与更新时间均使用北京时间（Asia/Shanghai，UTC+8），零点换日，周一开周。周、月趋势按周期结束日期筛选，当前周期统计到今天。查询上限为 365 天，缺少周期起点的最早一周或一月会跳过。
- 线上服务于 2026 年 12 月 14 日从 UTC 切换到北京时间。数据库只存每日汇总，历史日期保持原样。切换日仅覆盖北京时间 08:00 至次日 00:00，12 月 15 日起为完整的北京时间自然日。
- 点击「版本 / 系统 / 渲染器 / 渠道」查看按活跃人天计算的分布。功能采用率可重叠，无法计算时显示「—」。在「每日明细」中可导出整个所选区间的 UTF-8 CSV，无上报日补零。导出文件包含私有汇总数据，请妥善保管。
- 后台仅加载同源静态资源。标志复用仓库的 [Velo 图标](../ui/assets/logo.png)。已有部署更新时，在本机 `wrangler.deploy.toml` 同步模板的 `[assets]` 段后重新部署，保留原域名、D1 绑定和密钥，无需迁移数据库。

## 启用 Cloudflare Access

1. 在 Cloudflare 控制台为当前账号[启用 Zero Trust](https://developers.cloudflare.com/cloudflare-one/setup/)。先核对免费计划的付款资料和计费条款，再由账号所有人决定是否激活。
2. 在 Zero Trust 的「集成 → 身份提供商」中启用[邮箱一次性验证码](https://developers.cloudflare.com/cloudflare-one/integrations/identity-providers/one-time-pin/)。在「访问控制 → 应用程序」创建一个[自托管应用](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/)。同一个应用内为统计域名添加 `/admin`、`/admin/*`、`/v1/stats` 三个路径。不要覆盖整个域名，避免影响 `/v1/pulse` 与 `/health`。
3. 此应用只允许邮箱验证码，应用会话设置为 24 小时。使用一条 Allow 策略，Include 精确指定一个管理员邮箱。不要放行整个邮箱域或所有验证码用户。保存后确认匿名请求会被 Access 拦截，心跳和健康检查保持原状。
4. 将以下三项一起写入受 Git 忽略的 `wrangler.deploy.toml` 的 `[vars]` 段，再执行类型检查、测试、部署预检和部署。团队名只填 `https://<团队名>.cloudflareaccess.com` 中的团队名。应用 AUD 从应用详情复制。将示例值全部替换。

   ```toml
   [vars]
   ACCESS_TEAM = "team-name"
   ACCESS_AUD = "应用的 64 位十六进制 AUD"
   ACCESS_EMAIL_SHA256 = "管理员邮箱的 64 位小写 SHA-256 摘要"
   ```

   用当前 Wrangler 账号作为唯一管理员时，以下命令可生成邮箱摘要。摘要只用于核对已签名的身份，不能作为密钥。

   ```powershell
   $admin = (npx wrangler whoami --json | Out-String | ConvertFrom-Json).email.Trim().ToLowerInvariant()
   [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($admin))).ToLowerInvariant()
   ```

5. 登录后确认后台无需再输入查询密钥，退出后重新访问会要求认证。Worker 通过团队公钥验证 [Access 应用令牌](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/validating-json/) 的签名、签发方、受众、有效期、应用类型和邮箱。缺少任一配置、密钥获取失败或身份不匹配都会拒绝访问。密钥模式仅在三项配置全都不存在时启用。

启用后，原有脚本也需要先通过同一应用的 Access 认证。单独的 `STATS_API_TOKEN` 不再能访问查询接口。仍携带 Bearer 密钥的请求会额外校验密钥。如需恢复密钥模式，应先确认原密钥可用，再移除这三项配置并部署，验证后再调整 Access 策略。

## 隐私边界

- 公开上报只读取 `Content-Type`。私有查询使用 `Authorization` 或 `Cf-Access-Jwt-Assertion`。Access 通过 Cookie 管理后台会话，Worker 只核验签名断言，不将管理员邮箱、令牌或身份写入 D1。Worker 不读取客户端 IP、User-Agent、Cookie 或设备指纹，不打印请求或异常。
- 主表按北京时间日期、版本、系统、渲染器、渠道累加，功能表按同一日期、功能累加。两表通过一次 [D1 批量事务](https://developers.cloudflare.com/d1/worker-api/d1-database/) 一起提交或回滚。应用不建事件明细表。
- 默认关闭 [Workers Logs](https://developers.cloudflare.com/workers/observability/logs/workers-logs/)、`workers.dev` 和预览地址。不要为该路由开启请求日志、追踪、请求体采样或日志导出。Cloudflare 作为网络入口仍会处理连接信息，平台安全事件及其留存策略需单独核查。
- 同一维度组合可能只有一次上报。汇总结果仅供获准的管理员使用。不要在客户端分发令牌，也不要将令牌放进 URL。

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

测试使用 Node 内置测试器、Miniflare 和临时 D1，直接执行迁移中的 SQL。本地开发数据库保存在 `.wrangler/`。要测试私有查询，可在启动前创建已被 Git 忽略的 `.dev.vars`，写入 `STATS_API_TOKEN=<仅供本地使用的随机值>`，替换尖括号及其内容。启动后访问 [本地后台](http://127.0.0.1:8787/admin)。缺少令牌时查询接口返回 401。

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

Velo 客户端按本机日期、ISO 周（周一开始）、自然月的首次活跃情况分别设置 `d`、`w`、`m`，首次上报设置 `n`。同时满足多个条件时合并到一次请求中。仅在 `d=1` 时附上当天启用的功能列表。服务器按收到请求时的北京时间入账，其他时区的客户端可能产生周期偏差。

成功提交后返回空响应 204。校验失败返回 400，超限返回 413，内部失败返回 500。错误只含简短代码，如 `{"error":"invalid_pulse"}`。所有接口对未知路径返回 404，对错误方法返回 405 和 `Allow` 响应头。

### `GET /v1/stats?days=30`

Access 模式要求已验证的应用会话，Worker 校验失败返回 403。密钥模式通过 HTTPS 发送 `Authorization: Bearer <token>`。使用 [Workers Web Crypto](https://developers.cloudflare.com/workers/runtime-apis/web-crypto/) 对两个令牌的 SHA-256 摘要做常量时间比较。密钥未配置或凭据错误返回 401。`days` 默认为 30，接受 1 至 365 的整数，越界、格式错误或重复传入返回 400。成功响应为 JSON，禁止缓存。

| 字段 | 含义 |
| --- | --- |
| `days`、`from`、`to` | 包含今天在内的最近 N 个北京时间自然日，两端均包含 |
| `trend` | 按日期升序，每项含 `day`、`dau`、`wau`、`mau`、`new_users`。没有上报的日期省略 |
| `versions`、`os`、`renderers`、`distributions` | 各项分别以 `version`、`os`、`renderer`、`dist` 标识。`count` 是该维度累计 DAU，`share` 是它占全期累计 DAU 的比例（0 到 1）。省略零计数 |
| `features` | 每项含 `feature`、累计触发次数 `count` 和估算采用率 `adoption_rate`。无触发的功能省略 |

后台查询附加 `&calendar=1` 时返回两个额外字段。`since` 是补充查询的起始日，`prior` 为 `[since, from)` 范围内与 `trend` 同格式的每日汇总。它们只用于补全自然周、自然月和同期对比，不计入所选时段的日均、占比或 CSV。合计最多读取 365 天，鉴权要求不变。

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
