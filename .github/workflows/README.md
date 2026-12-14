# GitHub Actions workflow

[`windows.yml`](windows.yml) builds and tests KTranslator on Windows. It runs
when a branch is pushed, a pull request is opened or updated, or the workflow is
started manually. Manual dispatch requires the workflow file to exist on the
repository's default branch; a different branch can then be selected.
Tag pushes to commits containing this configuration do not trigger a build.
An older tagged commit may still contain a workflow that runs on tag pushes.

The workflow checks formatting, runs the Rust and packaging tests, and calls
`cargo dist` to create a portable Windows ZIP. The ZIP is uploaded as an
artifact for 7 days. Download it from the workflow run and extract it once to
obtain the `KTranslator` folder.

The build uses the version from `Cargo.toml`. It does not increment the version,
create a Git tag, or publish a GitHub Release. Instructions for local builds
are in the [project README](../../README.md#build).

## วิธีใช้งานภาษาไทย

`windows.yml` รันอัตโนมัติเมื่อ push หรือมี pull request และสามารถสั่งรันเองได้
โดยไฟล์ workflow ต้องอยู่ใน default branch ก่อนจึงจะกดรันเองและเลือก branch ได้
การ push tag ไปยัง commit ที่มีการตั้งค่านี้จะไม่เริ่ม build ซ้ำ ส่วน commit
เก่าอาจยังมี workflow ที่รันเมื่อ push tag

ระบบจะตรวจ format และรันทดสอบ จากนั้นใช้ `cargo dist` สร้าง ZIP สำหรับ
Windows ให้ดาวน์โหลดจากหน้า workflow run โดย artifact จะเก็บไว้ 7 วัน

เวอร์ชันของโปรแกรมและชื่อ ZIP ใช้ค่าจาก `Cargo.toml` ระบบไม่เพิ่มเลขเวอร์ชัน
สร้าง Git tag หรือเผยแพร่ GitHub Release อัตโนมัติ
