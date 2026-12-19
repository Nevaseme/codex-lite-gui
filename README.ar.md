<p align="center"><a href="README.md">English</a> · <b>العربية</b> · <a href="README.zh-CN.md">中文</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

<div dir="rtl">

<h1 align="center">🦀 codex-gpui</h1>

<div align="center">

**عميل Codex Desktop أصلي وسريع وخفيف مكتوب بلغة Rust لنظامي macOS وLinux، ومبني باستخدام GPUI.**

[![CI](https://img.shields.io/github/actions/workflow/status/i098/codex-gpui/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/i098/codex-gpui/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/i098/codex-gpui?style=for-the-badge&logo=github&label=&color=blue)](https://github.com/i098/codex-gpui/releases/latest)
[![License: MIT](https://img.shields.io/badge/MIT-teal?style=for-the-badge)](LICENSE)
[![Stars](https://img.shields.io/github/stars/i098/codex-gpui?style=for-the-badge&logo=github&color=orange)](https://github.com/i098/codex-gpui/stargazers)

[التثبيت](https://github.com/i098/codex-gpui/releases/latest) · [الوثائق](#مزيد-من-الوثائق) · [سجل التغييرات](CHANGELOG.md) · [المساهمة](CONTRIBUTING.md)

</div>

codex-gpui هو نقل مفتوح المصدر بلغة Rust لقسم Codex في تطبيق ChatGPT لنظام macOS. وهو موجّه لمن يريد عميل سطح مكتب صغيرًا وسريعًا لـ OpenAI Codex. بُني التطبيق باستخدام [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) ويشغّل `codex app-server` الحقيقي عبر stdio، وهو نقل JSON-RPC نفسه الذي يستخدمه التطبيق الأصلي.

الهدف هو مطابقة التطبيق الأصلي بالبكسل: التخطيط والنص والألوان والأيقونات نفسها، بكسل جهاز مقابل بكسل جهاز.

## الميزات

- **[المطابقة بالبكسل](docs/parity.md):** أداة اختبار ترسم كل شاشة دون نافذة وتقارنها بالمُصيِّر الأصلي؛ وتسرد الصفحة ما أُثبت وما لم يُثبت.
- **[واجهة Codex الخلفية الحقيقية](docs/architecture.md):** يتحدث التطبيق مع `codex app-server` ولا يعيد تنفيذ Codex.
- **[مجموعة الميزات الكاملة](docs/features.md):** computer use وSSH والطرفيات وskills والموصّلات وACP والنقل السحابي وتسجيل الدخول والتهيئة الأولى ومساحة عمل Security.
- **[القوائم والروابط الأصلية](docs/interaction.md):** قوائم الأذونات وإجراءات قائمة الأوامر والروابط العميقة.
- **[التحديثات داخل التطبيق](docs/release.md):** حزم الإصدارات وسياسة التحديث والإصدارات.
- **صغير وسريع:** يبدأ خلال 0.2 إلى 1.4 ثانية ويستهلك 155 ميغابايت من الذاكرة عند الخمول (انظر [الأداء](docs/performance.md)).

## البدء السريع

### ما هو codex

`codex` هو أداة [OpenAI Codex CLI](https://github.com/openai/codex) مفتوحة المصدر. وcodex-gpui واجهة لها: يشغّل التطبيق `codex app-server` ويعرض ما يعيده. تحتاج إلى ملف `codex` التنفيذي وإلى تسجيل الدخول بحساب ChatGPT أو بمفتاح API (شغّل `codex` مرة واحدة واختر **Sign in with ChatGPT**).

ثبّت `codex` بأحد الأوامر التالية (من [README الخاص بـ Codex CLI](https://github.com/openai/codex#installing-and-running-codex-cli)):

```sh
npm install -g @openai/codex          # npm
brew install --cask codex             # Homebrew
curl -fsSL https://chatgpt.com/codex/install.sh | sh   # macOS / Linux
```

يستخدم التطبيق أول `codex` يجده، بهذا الترتيب:

1. الملف الذي يحدده `$CODEX_BIN`؛
2. على macOS، النسخة المضمّنة في تطبيق ChatGPT ‏(`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`)؛
3. ‏`codex` الموجود في `PATH`.

### المنصات المدعومة

| المنصة | ملف الإصدار | الحالة |
| --- | --- | --- |
| macOS، ‏Apple silicon | `.dmg`، `.zip` | مدعوم |
| Linux، ‏x86_64 | `AppImage`، `.deb` | مدعوم |
| Windows، ‏x64 | `.msix` | يُبنى في CI (تعمل اختبارات الوحدة) |

لا يوجد ملف إصدار لأجهزة Mac ذات معالج Intel ولا لنظام Linux على arm64.

### الخيار A: التنزيل

نزّل الملف المناسب لمنصتك من [آخر إصدار](https://github.com/i098/codex-gpui/releases/latest)، وافتحه، وتأكد من تثبيت `codex` (انظر أعلاه).

### الخيار B: البناء من المصدر

ثبّت [`rustup`](https://rustup.rs). يثبّت الملف `rust-toolchain.toml` الإصدار Rust 1.98.1، لذلك يثبّته `rustup` عند أول بناء. ثم شغّل:

```sh
cargo run -p app --release
```

الإعداد من جهاز نظيف: [setup.md](setup.md). المتطلبات والخيارات ومتغيرات البيئة والاختبارات: [Build and run](docs/build-and-run.md).

## الأداء

يبدأ codex-gpui خلال 1.4 ثانية عند البدء البارد و0.2 ثانية عند البدء الدافئ، مقابل 11.1 و9.3 ثانية للتطبيق الأصلي. ويستهلك 155 ميغابايت RSS عند الخمول مقابل 2 034 ميغابايت. وحجم `.app` هو 107 ميغابايت مقابل 1.9 غيغابايت. الجدول الكامل وطريقة إعادة القياس: [الأداء](docs/performance.md).

## كيف يعمل

```mermaid
flowchart LR
    UI["codex-gpui window (GPUI)"] -->|"JSON-RPC over stdio"| S["codex app-server"]
    S -->|"threads, items, notifications"| UI
    R["Original renderer references"] -->|"pixel compare"| P["parity harness"]
    UI --> P
```

ترسل النافذة الطلبات إلى `codex app-server` وتعرض كل عنصر وكل إشعار يعيده. وترسم أداة المطابقة الشاشات نفسها وتقارنها بالأصل. انظر [Architecture](docs/architecture.md) للاطلاع على الـ crates وتدفق البيانات.

## بنية المستودع

- [`crates/`](crates/): مساحة عمل Rust: ‏`app` (الملف التنفيذي) و`bridge` (عميل app-server) و`ui` و`theme` و`shapes` و`textsys` و`parity`.
- [`docs/`](docs/): وثائق البناء والبنية والمطابقة والميزات والإصدارات والتدفقات.
- [`tools/`](tools/): سكربتات الالتقاط والاستخراج والمطابقة.
- [`refs/`](refs/): لقطات ومواصفات مرجعية للمُصيِّر الأصلي.
- [`fixtures/`](fixtures/): بيانات مسجّلة للاختبارات وأداة المطابقة.
- [`vendor/`](vendor/): حزم crates خارجية مضمّنة ومشتقّة.
- [`scripts/`](scripts/): سكربتات مساعدة.
- [`assets/`](assets/): موارد التطبيق المضمّنة.

## مزيد من الوثائق

ابدأ من [فهرس الوثائق](docs/README.md). الصفحات الرئيسية: [Build and run](docs/build-and-run.md) و[Features](docs/features.md) و[Architecture](docs/architecture.md) و[Parity](docs/parity.md) و[Releases](docs/release.md).
ملفات المشروع: [المساهمة](CONTRIBUTING.md) و[الأمان](.github/SECURITY.md) و[مدونة السلوك](CODE_OF_CONDUCT.md) و[سجل التغييرات](CHANGELOG.md).

## الترخيص

ترخيص MIT: يمكنك استخدام الشيفرة ونسخها وتعديلها وتوزيعها مع الإبقاء على إشعار الترخيص. انظر [LICENSE](LICENSE). تحتفظ الشيفرة الخارجية المضمّنة والمشتقّة بترخيصها الخاص في مجلدها.

</div>
