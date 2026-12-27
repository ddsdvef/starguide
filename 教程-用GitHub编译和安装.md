# 小白教程：用 GitHub 编译《星引 Starguide》，再装进游戏

> 你需要的只有三样：**GitHub 账号**、**手机的浏览器**、**Operit 的终端**（就是我能跑命令的那个黑框）。
> 全程不用装 Rust，也不用装 git —— 我写了个小脚本，用一条命令就把整个 `starguide/` 传上去。

---

## 先看全貌（一共 5 步，做完约半小时，剩下等 GitHub 跑）

```
① 注册/登录 GitHub  →  ② 生成一把“钥匙”(token)  →  ③ 跑一条命令上传
        ↓
④ 打开 Actions 等它跑完（第一次 20–40 分钟）  →  ⑤ 下载 starguide.hmod，放进游戏的 horizon-mods/
```

---

## 第 1 步：准备 GitHub 账号

1. 手机浏览器打开 <https://github.com>，点 **Sign up** 注册（邮箱 + 密码 + 用户名）。
2. 记住你的**用户名**（比如 `xiaoming123`），后面要用。

> 没有账号也能用别的方式编译，但 GitHub 是目前最省事的（免费、不用装 Rust）。
> 仓库建议选**公开（public）**：公开仓库的 Actions 分钟数**无限免费**；私有仓库每月只有 2000 分钟免费额度。

---

## 第 2 步：生成一把“钥匙”（Personal Access Token）

这把钥匙只给脚本用一次，用完可以作废。

1. 浏览器打开 <https://github.com/settings/tokens> （或：右上角头像 → Settings → 左下 Developer settings → Personal access tokens → **Tokens (classic)**）。
2. 点 **Generate new token** → **Generate new token (classic)**。
3. 填：
   - **Note**：随便写，例如 `starguide`
   - **Expiration**：选 `7 days`（7 天后自动失效，最安全）
   - **Select scopes**：勾 **两个**：
     - ☑ **`repo`**（上传代码）
     - ☑ **`workflow`**（仓库里有 `.github/workflows/ci.yml`，不勾会被 GitHub 拒绝）
4. 页面拉到最下面点 **Generate token**。
5. 出现一串 `ghp_xxxxxxxx...` 的字符，**立刻复制**（这页关掉就再也看不到了）。

> 这就是“钥匙”，不要发到公开群里。用完可以在同一个页面点 **Revoke** 作废。

---

## 第 3 步：跑一条命令，把代码传上去

打开 **Operit 的终端**（或者直接告诉我“帮我跑”，把 token 贴给我也行，见下面的方案 B），输入：

```sh
cd starguide
GITHUB_TOKEN=把刚才那串ghp_xxxx粘贴在这里 python3 tools/push_github.py --repo starguide
```

按回车。看到下面这样就成功了：

```
要上传的文件：57 个，共 339.2 KB
GitHub 账号：xiaoming123
已新建公开仓库：xiaoming123/starguide
  上传 10/57：...
  ...
✅ 上传成功：https://github.com/xiaoming123/starguide
   下一步：打开 https://github.com/xiaoming123/starguide/actions 看编译（第一次约 20–40 分钟）
```

小提示：
- 想先看看会传哪些文件（不联网）：`python3 tools/push_github.py --repo starguide --dry-run`
- 想建私有仓库：加 `--private`
- 以后改了代码想重新传：同一条命令再跑一次（会在原来的分支上追加一个新提交）

<details>
<summary><b>方案 B：不想自己敲命令，把 token 发我，我帮你跑</b></summary>

把 token 发我，我执行同一条命令，然后告诉你仓库地址。
（跑完你可以在 GitHub 的 token 页面点 **Revoke** 把它作废，之后我再用也无效。）

</details>

<details>
<summary><b>方案 C：有电脑、会用 git</b></summary>

```sh
cd starguide
git init -b main
git add -A
git commit -m "星引 Starguide 0.1.0"
git remote add origin git@github.com:<你的用户名>/starguide.git
git push -u origin main
```

</details>

---

## 第 4 步：看 GitHub 自动编译

上传成功后 GitHub 会**自动**开始编译（因为仓库里有 `.github/workflows/ci.yml`）。

1. 打开 <https://github.com/你的用户名/starguide/actions>。
2. 会看到一条叫 **build** 的记录：黄点 = 在跑，绿勾 = 成功，红叉 = 出错了。
3. 点进去能看到 4 个小步骤依次变绿：
   - `自检（python，几秒）` → 立刻绿
   - `编译校验 + 打包` → 这一大步里会：装 Rust 1.99.1 → 下载 `cargo-horizon-mod` → `cargo horizon-mod check` → `cargo test` → `cargo horizon-mod build`
4. 第一次大约 **20–40 分钟**（主要是下载和编译 SDK 依赖）。第二次起有缓存，会快很多，大概 5 分钟。
5. **这期间你可以去做别的**，页面不用一直开着；回来刷新即可。

> 如果中途变成红叉：点开红叉那一步，把**最后 20 行**复制给我；或者直接看下面第 6 步说的 `check.log`。

---

## 第 5 步：下载 `starguide.hmod`

1. 等那次 `build` 变成绿勾后，点进这次运行。
2. 页面**最下面**有一块 **Artifacts**，里面有一项 **`starguide-build`**，点它下载（得到一个 `.zip`）。
3. 用手机解压这个 zip，里面会有：
   - **`starguide.hmod`** ← 这是我们要的模组包
   - `check.log`、`test.log`、`build.log` ← 日志，出错时才看
4. 把 `starguide.hmod` 放到游戏目录的 **`horizon-mods/`** 文件夹里：
   - 就是 Starling（Horizon）的**游戏文件夹**（有 `saves/`、`mods/` 的那个）下面的 `horizon-mods/`；
   - 没有 `horizon-mods/` 就自己新建一个；
   - 如果启动器里有「模组 / Mods」页面能直接导入 `.hmod`，也可以从那里选这个文件。
5. 启动游戏。**第一次装原生模组**时，启动器可能会弹「这个模组包含原生代码，是否信任 / 允许」之类的提示——要**允许**（`--trust-native-code`）。
6. 进游戏里，按 **`K`** 键，或聊天框输入 `/xg`，就能打开**星图屏**了。

> 要求游戏版本是 **26.3**（模组里写死的），别的版本会加载失败。

---

## 第 6 步：出错怎么办（最有用的一步）

第一次编译**很可能**会报几个错（SDK 一直在更新，我们是用源码“纸面核对”的，没真编译过）。
这时候你要做的事只有一件：**把日志发我**。

拿日志的两个办法（任选一个）：
1. 那次运行的 Artifacts 里下载 `starguide-build.zip`，里面有 `check.log`（编译错）和 `test.log`（单元测试错）——把它整份发我；
2. 或者点开红叉的那一步 → 复制最后 20–30 行发我。

我照着 `docs-api-notes.md` 里的签名表改完，你再跑同一条命令重传（第 3 步）、或者直接在 GitHub 上改文件也行——每次 push 都会自动重新编译。

---

## 常见问题

| 现象 | 原因 / 怎么办 |
| --- | --- |
| 脚本报 `[401]` / `[403]` | token 不对，或没勾 `workflow`（要同时勾 `repo` + `workflow`），重新生成一个 |
| 脚本报 `[404]` | 仓库名写错，或 token 看不到这个私有仓库 |
| Actions 里报 `refusing to allow a Personal Access Token to create or update workflow` | token 少了 `workflow` 权限 |
| Actions 红了，报 `cargo check ... failed` | 正常，第一次就是来抓这些的 → 把 `check.log` 发我 |
| 下载不到 Artifacts | 只有成功/部分成功的运行才保留；跑的时候耐心等，页面底部会刷新出来 |
| 游戏里没有 `K` 键反应 | 确认模组在模组列表里是**启用**的、游戏版本是 26.3、`horizon-mods/` 放对了位置 |

---

## 附：这一整套在后台做了什么

| 步骤 | 命令 | 说明 |
| --- | --- | --- |
| 自检 | `python3 tools/validate_pack.py …` / `lint_rs.py src` | 几秒：任务包 35 任务 / 57 步 / 8 委托的校验 + Rust 静态检查 |
| 校验 | `cargo horizon-mod check --uses` | 下载 pin 住的 SDK（`.horizon/sdk/`）、对电脑和 wasm32 各编译一次、扫出模组用到哪些 API |
| 单测 | `cargo test` | `src/*.rs` 里 72 个单元测试（纯逻辑，不依赖游戏） |
| 打包 | `cargo horizon-mod build` | 生成 `target/horizon-mod/starguide.hmod`，并用官方预编译切片把原生库真编一遍 |
| 上传 | `actions/upload-artifact` | 把 `.hmod` 和 3 份日志打包成 `starguide-build` 给你下载 |
