# Keyboard above Windows shell menus

The ordinary portable build has normal HWND_TOPMOST behaviour. That does not
guarantee placement above Start, Search, or other protected shell surfaces.
Running as administrator alone is not an implementation of UIAccess.

## Overlay architecture and privileges

Reverse Controller has two related but separate responsibilities:

1. **Controller input and Windows automation:** the normal installed app
   continues to request administrator rights for input to applications that
   are themselves elevated, as the user expects. The portable build
   remains supported.
2. **A trusted accessibility keyboard overlay:** it uses a per-pixel
   transparent `WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE` window,
   with no separate DWM Acrylic system backdrop. Show/hide transitions are
   serialized, the overlay is cloaked when hidden, and the keyboard
   renderer draws its own rounded panel. These rules apply to ordinary
   unsigned builds too and target the ghost-grey-background defect.

If a **signed and protected** UIAccess-enabled build is used, Windows may
permit the keyboard to remain available above protected shell surfaces
such as Start and Search. This is closer to an accessibility keyboard; it
does **not** turn the project into the built-in Windows Touch Keyboard, TSF
input processor, a SYSTEM process, or a separate desktop. Replacing the
operating-system keyboard requires a distinct Windows input integration
project and does not follow from running this program as administrator.

**Never** attempt to bypass UAC, disable secure desktop, or silently
install a trusted root certificate. The normal unsigned EXE is not
UIAccess-capable. The `--doctor` report shows the actual `TokenUIAccess`
value, not a build-time assumption.

The optional accessibility build now requests highestAvailable alongside
uiAccess=true; this keeps the administrator-launch preference for admin
accounts. UIAccess is still granted only after signature and location
validation, not by elevation alone.

**Bootstrap limitation:** a uiAccess=true binary cannot be treated as a
regular self-installer launched from Downloads. Windows may reject running
the executable in a user-writable location before it can install itself.
A production package needs a **separate standard signed installer** that
copies the verified accessibility binary to Program Files with consent.
Only then can the protected UIAccess binary be started. Until the certificate
and secure bootstrapper exist and pass Windows 10/11 acceptance, the regular
non-UIAccess EXE and portable ZIP remain the supported distributions.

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
Install the signed executable with a separate elevated bootstrapper under
Program Files, then confirm the actual TokenUIAccess value using --doctor.
Accept Start/Search placement and preserved typing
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
