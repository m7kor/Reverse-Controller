# Keyboard above Windows shell menus

The ordinary portable build has normal HWND_TOPMOST behaviour. That does not
guarantee placement above Start, Search, or other protected shell surfaces.
Running as administrator alone is not an implementation of UIAccess.

The opt-in `ui-access` feature embeds a Windows accessibility manifest. This
application provides an on-screen keyboard and controller input for desktop
accessibility. Windows must also trust its Authenticode signature, and it must
be installed in an administrator-protected location such as Program Files.
The feature alone does not grant the privilege. Startup diagnostics record the
actual TokenUIAccess value. Do not describe `ui_access=false` as shell overlay
support, even when the manifest was built with the feature enabled.

Build-only verification (the unsigned output must not be launched):

```powershell
cargo build --locked --release --features ui-access --target x86_64-pc-windows-msvc
```

When the maintainer has a trusted code-signing certificate, `scripts/package.ps1`
accepts `-UiAccess`, `-CertificateThumbprint`, `-TimestampUrl`, and optionally
`-SignToolPath`. It signs the packaged copy, requires a trusted timestamped
signature, verifies it, and only then creates its checksums and ZIP. It does not
create certificates, change trust stores, or change Windows security policies.
Install that signed package using its normal installer, and confirm the runtime
log reports `ui_access=true`. Accept Start/Search placement and preserved typing
focus on Windows 10/11 before publishing. Do not expect access to the secure UAC
desktop or logon screen.

Microsoft references:
- https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-securityoverview
- https://learn.microsoft.com/en-us/cpp/build/reference/manifestuac-embeds-uac-information-in-manifest

## الحالة الحالية

رمز اللغة أصبح كرة أرضية مرسومة دون الاعتماد على خط emoji. رُفع الكيبورد
دون استدعاء تنشيط قد يغيّر تركيز الكتابة. مسار UIAccess جاهز للبناء والتوقيع،
لكن النسخة المحمولة غير الموقعة لا يُدّعى أنها أصبحت فوق قائمة ابدأ. يلزم
توفير شهادة موثوقة وتثبيت النسخة الموقعة ثم قبولها على الجهاز.
