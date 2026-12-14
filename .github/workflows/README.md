# GitHub Actions workflows

This folder contains the Windows CI and beta release workflows. Instructions for
building and testing locally are in the [project README](../../README.md#build).

## Windows CI

[`windows.yml`](windows.yml) runs on push, pull request, or manual dispatch. It
checks formatting, tests beta version selection, runs the Rust and packaging
tests, then uses `cargo dist` to build and package the Windows release. The resulting versioned ZIP
is uploaded directly as an artifact and is retained for 7 days. Extract it once
to obtain the `KTranslator` folder. This CI build uses the default version from
`Cargo.toml`; it does not select or increment a release version.

## Manual beta release

[`beta-release.yml`](beta-release.yml) is started manually and creates a **draft
prerelease**. The workflow file must be present on the repository's default
branch before GitHub can run it manually. It can then be run for a selected
branch:

1. Open **GitHub → Actions → Create beta release → Run workflow**.
2. Select the branch to release and start the workflow.
3. After it completes, review the draft and package in **Releases**, then
   publish the draft when ready.

The workflow checks existing Git tags and releases, runs tests, builds the ZIP,
pushes an annotated tag, and creates the draft. It requires permission to write
repository contents. It sets `KTRANSLATOR_BUILD_VERSION` during the build so the
executable version and ZIP filename agree; it does not modify `Cargo.toml`.

When no matching beta tags or releases exist, the first version is
`v0.1.0-beta`. Later runs increment the patch version. Existing versions are
not overwritten: if `v0.2.9-beta` exists, the next version is `v0.2.10-beta`.
To restart from `v0.1.0-beta`, remove the old matching tags **and releases**
yourself before running the workflow. If draft creation fails after the tag is
pushed, inspect the existing tag and artifact before retrying.

## วิธีใช้งานภาษาไทย

**Windows CI** ทำงานเมื่อ push, เปิด pull request หรือสั่งรันเอง โดยตรวจ
format และทดสอบก่อน build ZIP สำหรับ Windows ไฟล์ artifact เป็น ZIP ชั้นเดียว
และเก็บไว้ 7 วัน โดยใช้ version เริ่มต้นจาก `Cargo.toml` ไม่ได้เพิ่มเลข release
อัตโนมัติ

**ออก beta:** ตรวจว่าไฟล์ workflow อยู่ใน default branch แล้วเปิด **Actions →
Create beta release → Run workflow** เลือก branch และเริ่มรัน ระบบจะตรวจ
version เดิม ทดสอบ สร้าง ZIP และ tag แล้วเตรียม draft prerelease ให้ตรวจและ
กดเผยแพร่เองในหน้า Releases

หากไม่มี beta tag หรือ release ที่ตรงรูปแบบ ระบบเริ่มที่ `v0.1.0-beta` และเพิ่ม
เลข patch ในรอบถัดไป โดยไม่เขียนทับ version เดิม เช่น หากยังมี `v0.2.9-beta`
รุ่นถัดไปจะเป็น `v0.2.10-beta` หากต้องการเริ่มใหม่ ต้องลบ tag **และ release**
เก่าด้วยตัวเองก่อนรัน หากสร้าง draft ไม่สำเร็จหลัง push tag ควรตรวจ tag และ
artifact ที่อาจสร้างไปแล้วก่อนรันซ้ำ
