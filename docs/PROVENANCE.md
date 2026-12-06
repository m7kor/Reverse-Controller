# Implementation provenance

On 2026-12-06 the maintainer clarified that Reverse Controller was built from
scratch in Rust. The reference application's behavior was studied; its source
code was not reused and its executable is not distributed with this project.
Historical descriptions such as “port” and “matching the original” refer to
behavioral compatibility, not copying original implementation text.

Project-owned implementation, documentation, and artwork use the current
PolyForm Noncommercial 1.0.0 license. Dependencies and bundled fonts keep their
own notices; regenerate them using `python scripts/generate-notices.py` when
Cargo.lock changes. New contributions should record their origin and license.

## توضيح المالك

أوضح مالك المشروع بتاريخ 6 ديسمبر 2026 أن التطبيق بُني من الصفر بلغة Rust.
الإشارة إلى دراسة البرنامج المرجعي تعني فهم السلوك، وليست نقل شفرته الأصلية
أو توزيع ملفاته التنفيذية. عبارات «port» التاريخية تصف توافق السلوك.
