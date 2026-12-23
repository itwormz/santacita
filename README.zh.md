<p align="center">
  <img src="assets/santacita-icon.svg" width="144" height="144" alt="SantaCita logo">
</p>

<h1 align="center">SantaCita</h1>

<p align="center">
  用于在 ICP Plus 上查找 <b>Toma de huellas / TIE</b>、<b>Autorización de regreso</b> 和 <b>Recogida de TIE</b> 预约的助手。<br>
  <sub>免费 · 源代码公开 · macOS、Windows、Linux</sub>
</p>

<p align="center">

🇨🇳 **简体中文** · 🇬🇧 [English](README.md) · 🇷🇺 [Русский](README.ru.md) · 🇪🇸 [Español](README.es.md)

</p>

<p align="center">

[![最新发布版本](https://img.shields.io/github/v/release/itwormz/santacita?sort=semver&label=release&color=626bdf&logo=github)](https://github.com/itwormz/santacita/releases)

</p>

**💜 支持开发**

如果这个应用帮到了你，欢迎捐助，支持它的开发和维护。

[![在 GitHub 上支持](https://img.shields.io/badge/%E5%9C%A8%20GitHub%20%E4%B8%8A%E6%94%AF%E6%8C%81-ea4aaa?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/itwormz)
[![加密货币捐赠](https://img.shields.io/badge/%E5%8A%A0%E5%AF%86%E8%B4%A7%E5%B8%81%E6%8D%90%E8%B5%A0-5b5bd6)](https://nowpayments.io/donation/itworm)

SantaCita 是一款桌面应用，帮助你预约 Toma de huellas / TIE、Autorización de regreso，以及领取已制好的证件（Recogida de TIE）。它会自行打开预约网站并持续查看，在需要时填写你的资料，并带你进入选择 cita 的页面，同时不超出网站的限制。时间由你选择（日历页面上选择日期），CAPTCHA 由你识别。在已关联的 Telegram 聊天中回复 CAPTCHA，即表示授权预约该时段。

应用使用你电脑上已经安装的浏览器。

## 🔐 需要证书或 Cl@ve

目前，没有数字证书或 [Cl@ve](https://clave.gob.es) 几乎不可能约到 cita。如果两者都没有，请先申请：[个人证书（FNMT）](https://www.sede.fnmt.gob.es/certificados/persona-fisica) 或 Cl@ve。办理过程很简单。机器人正是用这种方式登录网站的。Recogida de TIE 不需要登录。

## 🤖 机器人如何工作

SantaCita 默认的基础每日次数是 **每天 10 次检查**。这是应用的计划目标。网站有它自己的限制；有可用的估算时，SantaCita 会使用自适应每日次数。

该服务对尝试次数有严格限制：目前 **每个 NIE 每天 10 次 cita 请求**。超过之后，该 NIE 会被封禁，当天无法再约到 cita。因此机器人不会盲目提交表单，只在有机会成功时才花费一次尝试：

1. 用证书登录，到达填写数据的页面，**不填写任何内容**。
2. 定期检查该页面，等待“没号”提示消失。
3. 提示消失后，**从头再完整走一遍**到同一页面的流程，确认这不是偶然。
4. 如果“没号”没有再次出现，**这时才**填写你的数据，并继续进入选择 cita 的步骤。

这样，每天十次请求都不会浪费在没有号的检查上。

### Recogida de TIE

预约领取已制好的证件不需要登录：网站会直接进入填写 NIE 和姓名的页面。要知道有没有 cita，唯一的办法是提交数据，而网站 **每天允许 10 次这样的尝试**。因此机器人会把这些尝试分散到工作时间内：

- 如果启动时正处于工作时间内（默认 08:00–20:00），第一次尝试会在你启动后立即进行；
- 其余尝试均匀分布在工作时间内，每次都会稍微错开一点；
- 你每添加一个“关键时刻”（办事处通常放出 cita 的时间），机器人会尝试两次：在该时刻之后 30 秒和 2 分 30 秒；
- 两次尝试之间，机器人会停在显示最后一个已发放批次的办事处页面等待；到了时间，它会点击“Entrar”并立即填写你的数据；
- “立即尝试”会不等待就开始一轮。当天的尝试用完后，机器人会等到第二天早上。

搜索界面和 Telegram 的 /status 会显示你的办事处最后一个已发放的批次。

## 🚀 快速开始

1. 从 [Releases](https://github.com/itwormz/santacita/releases) 下载适用于你系统的最新版本并安装（见下方“安装”）。
2. 创建一份资料：省份、业务、登录方式（Recogida de TIE 则是保管你证件的办事处）和申请人资料。
3. 开始搜索，并在打开的浏览器中登录网站。
4. 出现 cita 后，选择办事处和时间（日历页面上选择日期）。在浏览器中完成操作，或在已关联的 Telegram 私人聊天中回复当前的 CAPTCHA。

## ✨ 功能

- 👤 [资料](#-资料) · 🌐 [浏览器](#-浏览器)
- 🔎 搜索：[如何运行](#-搜索) · 🎮 [控制](#-控制) · 🛡️ [防封保护](#-防封保护)
- 📊 [统计和日志](#-统计和日志) · 🔔 [通知](#-通知) · 🩺 [诊断](#-诊断)
- 🗂️ [导入数据](#-导入数据) · ⬆️ [更新](#-更新)

### 👤 资料

一份资料就是一次配置好的搜索：省份、业务、登录方式（证书或 Cl@ve）、申请人资料、时间设置、防封保护和通知。Recogida de TIE 的资料没有登录方式，而是记录保管你证件的办事处，以及它每天十次尝试的时间安排。你可以创建多份资料并在它们之间切换。

<p align="center"><img src="docs/images/profile-dark.png" width="720" alt="资料编辑器"></p>

### 🌐 浏览器

SantaCita 会在你的浏览器中打开一个单独的配置：不会动你日常使用的标签页和数据。

- Windows：Chrome、Brave、Edge、Chromium、Firefox。
- macOS：Chrome、Brave、Chromium、Firefox。
- Linux：Chrome、Brave、Chromium、Firefox。不支持 Snap 版本。

新资料会使用找到的第一个基于 Chromium 的浏览器（优先 Chrome），没有的话使用 Firefox。

### 🔎 搜索

- 机器人打开网站、登录并到达申请人表单，然后等待“没号”提示消失，并按你设置的暂停时间刷新页面。
- 出现 cita 时，它会填写你的资料并继续进入选择步骤。如果只有一个可用办事处，它会自己选中。如果有多个，请在浏览器中选择，或在已开启办事处提醒的、已关联的 Telegram 私人聊天中选择。以第一条有效的 Telegram 回复为准。
- 在 Telegram 中，回复当前的 CAPTCHA 即表示授权预约所选时段：SantaCita 会填写预约页面、勾选必选项、点击“Confirmar”，并在 ICP 确认后发送预约号（“Nº de Justificante de cita”）。如果页面显示日历，CAPTCHA 会立即与有空余 cita 的日期一同发送：验证码将预约所选日期（默认任意日期）的 cita，具体时间由 SantaCita 在空余时间中选择。如果该日期已没有空余时间，SantaCita 会告知你，并保留验证码，等你选择其他日期；验证码错误时，会发送新的 CAPTCHA 以及仍有空余的日期。对于你选择的时段，如果验证码错误，只要该时间仍可选，它会再次选择同一时间并发送新的 CAPTCHA。CAPTCHA 下方的按钮用于拒绝该预约。点击“Confirmar”后，页面会保持原样打开，方便你自行核对和保存。

机器人如何应对“没号”，在资料中设置：

- **重新检查是否有预约**（默认开启）。提示消失后，机器人会重新走一遍流程，只有在提示没有再次出现时才填写你的数据。关闭后，它会立即填写数据。
- **申请人表单。**“没号时等待”（默认）：显示该提示期间不填写数据。“填写并继续”：即使有该提示也会填写数据，而这种空检查可能会用掉每天十次请求中的一次。
- **收到“没号”结果后。**开始新一轮，或通过 Salir 返回。

<p align="center"><img src="docs/images/monitor-dark.png" width="720" alt="搜索界面"></p>

### 🎮 控制

- 暂停、继续，以及在选择日期后返回搜索。
- “浏览器”按钮会把浏览器窗口置于最前。
- 如果机器人等待期间你在页面上输入，或点击输入框、按钮或链接，搜索会暂停，以免机器人和你同时操作页面；点击“继续”让机器人接着运行。刷新页面（F5）不会暂停搜索，滚动和点击空白处只会让机器人停止移动光标一分钟。
- 搜索过程中，时间设置和防封保护会立即生效；资料的其他更改在下次启动时生效。

### 🛡️ 防封保护

- 输入、点击和滚动都模拟人的节奏（输入和滚动速度在资料的时间设置中设定）。
- 每次会话都会以各自的大小和位置打开浏览器窗口。
- 如果网站打不开或会话被拒绝，应用会用干净的配置重启浏览器并继续搜索。
- 如果再次被拦截，下一次会话会改用另一个已安装的浏览器；如果这样也没用，搜索会等待拦截延迟（默认 610 秒）。

<p align="center"><img src="docs/images/timings-dark.png" width="720" alt="时间设置和防封保护"></p>

### 📊 统计和日志

统计、日志和成就会在多次运行之间保留。已确认的预约可以添加到日历，搜索统计可以分享。

### 🔔 通知

需要你操作或搜索已停止时，机器人会发出通知。

**通知方式**

- 🔊 **声音。**需要你操作，或搜索因错误停止时，电脑会发出提示音。
- ✈️ **Telegram。**聊天消息：需要机器人 token 和接收人。
  在已关联的私人聊天中发送 `/menu`，可以在应用打开时查看所选资料的状态和搜索控制。在私人聊天中，日历每个日期最多显示九个时间按钮。日期旁会显示还有多少个可选时间。打开日期即可查看当天的全部时间。办事处、日历和控制按钮在消息发出五分钟后失效。已关联聊天的第一条消息会说明机器人会发送什么、何时发送。Cl@ve Móvil 登录提醒带有一个打开应用的按钮；如果应用打开后没有出现登录请求，请再点一次。
- 🔗 **Webhook。**向你的 HTTPS 地址发送请求；请求头和模板可选。

**通知内容**（Telegram 和 webhook 的事件在资料中选择）

- **登录：**你需要在网站上登录。
- **选择办事处：**有多个办事处，需要你选择。
- **选择 cita：**找到了 cita，你可以选择时间。
- **搜索停止：**搜索因错误停止。
- **未知页面：**机器人在一个无法识别的页面上停留了一分钟。默认关闭；每个页面只发一条消息。

机密信息保存在系统凭据存储中。

### 🩺 诊断

“诊断报告”会收集应用运行情况的信息，用于排查问题。报告包含哪些内容，以及如何从中删除个人数据：[诊断和隐私](docs/PRIVACY.md)。

### 🗂️ 导入数据

首次启动时，SantaCita 会查找已安装的 Python 版应用，并复制其中的资料、统计、成就和日志。原始数据保留在原处；SantaCita 把自己的数据放在单独的 `SantaCita` 文件夹中。在设置中再次导入只会补充缺少的数据，不会替换你当前的资料。

导入前请关闭 Python 版应用。你需要在浏览器中重新登录。旧的便携版文件夹不会被自动找到：请保留其中的 `data` 文件夹，并使用一份副本。

**🪟 Windows 便携版。**解压整个 ZIP。`portable.flag` 文件会让数据保存在程序旁边的 `data` 文件夹中。要迁移旧的便携版数据，请在首次启动前把旧的 `data` 文件夹复制到新的便携版文件夹中，并保留原件。

### ⬆️ 更新

在“关于”中、启动时以及每天一次检查更新。下载和安装通过按钮开始。安装前会检查 SHA256 和 Sigstore 构建来源证明；未通过检查的安装包不会安装。Windows 便携版会替换程序并重启，保留 `data`。

“提供测试版”设置会在稳定版之外，加入后续版本（0.5.0 及以上）的测试版。默认关闭，可从 Python 0.3.8 导入。

“防止电脑进入睡眠”设置（默认开启）会在搜索运行期间阻止电脑自行进入睡眠：电脑睡眠后，浏览器和搜索都会停止。屏幕仍会照常关闭和锁定，合上笔记本盖子或选择“睡眠”仍会让电脑睡眠。macOS 和 Windows 会自行处理；Linux 使用 `systemd-inhibit`，搜索运行期间它也会拒绝“睡眠”：请在搜索停止后再选择一次（合上盖子仍然有效）。

<p align="center"><img src="docs/images/settings-dark.png" width="720" alt="应用设置"></p>

## 📥 安装

SantaCita 可在 macOS（Apple Silicon 和 Intel）、Windows 10 和 11（x64）以及 Linux（x64）上运行。

| 系统 | 文件 |
| --- | --- |
| macOS Apple Silicon | `SantaCita-<version>-macOS-Apple-Silicon.dmg` |
| macOS Intel | `SantaCita-<version>-macOS-Intel.dmg` |
| Windows x64 | `SantaCita-<version>-windows-x64.msi` 或 `-portable.zip` |
| Linux x64 | `SantaCita-<version>-x86_64.AppImage` |

**🍎 macOS。**打开 DMG，把 SantaCita 拖入“应用程序”。应用未经公证，如果被阻止，请打开“系统设置 → 隐私与安全性 → 仍要打开”。

**🪟 Windows。**运行 MSI（如有需要，它会自行安装 WebView2），或解压整个便携版 ZIP。SmartScreen 可能会要求点击“更多信息 → 仍要运行”。

**🐧 Linux。**为 AppImage 添加可执行权限（`chmod +x file.AppImage`）并运行。它需要 `fuse3`；如果没有，请安装（`sudo apt install fuse3`、`sudo dnf install fuse3`、`sudo pacman -S fuse3`），或用 `--appimage-extract-and-run` 启动该文件。浏览器不能是 snap 版本：请使用 `.deb` 安装包的 Chrome，或 Mozilla APT 软件源中的 Firefox。

## 🕰️ 如果新版本不适合你

0.4.0 之前的版本用 Python 编写，并自带 Camoufox 浏览器；它们的代码保留在 [`ceh-python`](https://github.com/itwormz/santacita/tree/ceh-python) 分支中。如果 0.4 及以后的版本无法配合你的浏览器使用，可以暂时使用 [0.3.8](https://github.com/itwormz/santacita/releases/tag/v0.3.8)。

## ⚠️ 限制

**🌍 所有系统**

- 需要已安装的浏览器；通知需要系统凭据存储。
- 可能出现网站错误、HTTP 429 限制和重新登录。不保证能约到。
- [诊断和隐私](docs/PRIVACY.md)。分享报告前请删除个人数据。

**🍎 macOS。**应用需要 Telegram token 时，系统可能会要求输入钥匙串密码。

**🪟 Windows。**使用 WebView2。MSI 会自行安装它（需要联网；再次运行 MSI 可以修复失败的安装）。便携版 ZIP 需要自行安装 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。

**🐧 Linux。**需要图形桌面、glibc 2.35 或更新版本（Ubuntu 22.04、Debian 12、Fedora 36 及更新版本）、Mesa GL/EGL 库，以及 Secret Service 密钥环（gnome-keyring 或 KWallet）。已在 Ubuntu 22.04、Fedora 37、Kali 和 Arch 的容器中测试；真实 GPU、Wayland、托盘和通知尚未验证。在原生 Wayland 下，你可能需要手动打开浏览器窗口。

## 🎯 用途

这是一个帮助你为自己预约的独立项目，与西班牙政府机构无关。不用于转售预约或批量抢号。

按现状提供，不保证能够运行，也不保证能约到。用户有责任遵守法律和服务规则。

## 📣 致相关主管部门

获得一项必须办理的行政手续，不应取决于一个人能否连续几周刷新页面、猜测预约何时放出，或不得不求助于收费中介。

我认为，一个要求外国人这样做的系统损害了他们的尊严，也给获得公共服务设置了实际障碍。需要透明的排队机制、明确的等待时间、有号通知，以及在线预约之外便于使用的替代方式。

针对自动化的措施也可能妨碍普通用户。保护服务时应考虑误判，并提供清晰的恢复访问流程。一个只想完成必须办理的行政手续的人，不应该被迫理解反机器人防护的技术原理。

这个项目之所以存在，是因为普通的预约流程需要付出不成比例的精力。我希望官方服务的改进能让这类助手不再必要。

### 黑市及其公共成本

不透明的预约流程和普通渠道的访问困难，为黑市创造了有利条件，使免费公共服务的获取变成了商品。西班牙内政部曾通报，对利用自动化批量抢占预约并转售的团伙进行了调查。这类行为进一步妨碍了为自己预约的人。

后果不只是给外国人带来不便：打击囤积和转售预约需要警方调查、技术专家分析和司法介入。我认为，一个便于使用且透明的分配系统，应当在依法打击滥用的同时，消除滋生这一市场的条件。

公共预约应按照清晰、公平的规则分配，而不应变成技术能力或申请人支付能力的竞争。

官方调查案例：

- **2023 年 5 月 12 日：** 内政部通报逮捕 69 人，另有 25 人因涉嫌参与犯罪组织和损害计算机系统而接受调查。该调查由巴伦西亚第 8 预审法院负责；据警方称，预约被抢占后以 30–200 欧元的价格转售。[内政部声明](https://www.interior.gob.es/opencms/es/detalle/articulo/La-Policia-Nacional-desmantela-un-entramado-que-bloqueaba-el-sistema-de-citas-online-de-extranjeria-mediante-un-bot-informatico/)。
- **2024 年 11 月 27 日：** 内政部通报，在阿利坎特、穆尔西亚和巴伦西亚逮捕 21 人，调查涉及出售预约、用机器人阻塞系统以及伪造证件。[内政部声明](https://www.interior.gob.es/opencms/es/detalle/articulo/La-Policia-Nacional-desarticula-un-grupo-criminal-dedicado-a-la-venta-fraudulenta-de-citas-de-extranjeria-mediante-bots/)。

这些是关于调查和逮捕的通报，并不代表已有最终的刑事定罪。

### 你的权利和求助渠道

- **法律依据：** [Ley 39/2015](https://www.boe.es/eli/es/l/2015/10/01/39) 第 12 条和第 13 条规定，应为电子服务提供协助，并以尊重的态度对待民众，便利其行使权利和履行义务。这些条款并不授权自动化。
- **技术错误和拦截：** [官方预约支持页面](https://sede.administracionespublicas.gob.es/pagina/index/directorio/ayuda_cita_previa) 列出了电话 060 和技术咨询表单。该渠道处理技术问题。
- **关于获得公共服务的投诉：** 向 Defensor del Pueblo（人民卫士）投诉是免费的，外国人无论法律身份如何都可以投诉，也不需要律师。[谁可以投诉以及如何投诉](https://www.defensordelpueblo.es/el-defensor/como-te-podemos-ayudar/) · [提交投诉](https://portal-sac.defensordelpueblo.es/es/form/queja)。投诉不会中止行政期限。
- **官方建议：** Defensor del Pueblo 已经 [呼吁改善预约渠道](https://www.defensordelpueblo.es/resoluciones/dificultades-para-concertar-cita-previa-para-solicitar-asilo/) 并及时完成预约。

如果你遇到同样的问题，请记录尝试的日期、错误信息和向支持渠道的咨询。如实描述你自己的经历，并通过官方渠道提交。有据可查的投诉有助于反映问题的规模。请勿公开 NIE、DNI 或护照号码、证书、cookie 或其他个人数据。

## 🧰 开发

Rust、Tauri 2、Svelte 5 和 TypeScript。SQLite 以及兼容的 YAML 资料。通过 CDP / WebDriver BiDi 控制浏览器。

[构建和检查](docs/BUILD.md)

**开发者窗口。**在“关于”窗口右下角的小扳手图标上连点三下即可打开。它会开启对搜索经过页面的记录，你手动操作浏览器时也会记录：每个页面的结构、表单和可见文字、一份 HTML 副本和一张截图，以及页面之间的路径，保存在 `data/learning` 文件夹中。文字和 HTML 中的资料、电话、电子邮箱和 DNI/NIE 会被抹去；截图显示页面原样。启动时设置 `CEH_LEARNING=<folder>` 仍然可以开启记录。该窗口还会显示机器人正在做什么，打开最新的记录和最新一次会话的诊断文件夹（其中的页面、步骤和对网站的请求），把上一次会话导出为 zip 供开发者查看，并检查网站的起始页能否打开。诊断会读取网站的每一个页面，无论其路径如何（马德里使用 `icpplustiem`）。

## 💜 致谢

感谢帮助传播这个项目的朋友：

- <a href="https://t.me/bcn_today"><img src="docs/images/bcn_today.png" width="20" height="20" alt=""> BCN Today</a>
- <a href="https://t.me/spain_pass"><img src="docs/images/spain_pass.png" width="20" height="20" alt=""> Испанский Паспорт</a>

## 📄 许可证

[PolyForm Noncommercial 1.0.0](LICENSE)。允许非商业性的使用、复制、修改和分发，但须保留许可证条款和版权声明。不允许商业使用。本许可证适用于本项目的代码；第三方组件保留各自的许可证。
