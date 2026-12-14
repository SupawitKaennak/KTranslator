# Release review checklist

This document records the current review status; it is not legal advice or a
claim that distribution or commercial use has been cleared. Recheck sources
and the exact binary/model versions before publishing a release.

## Licensing and provenance

- KTranslator's repository identifies the project license as GPL v3; see
  `LICENSE`. Review the distribution obligations for the intended release.
- The portable-package script generates `third-party/INDEX.md` from Cargo
  metadata and copies license files available in downloaded crates or verified
  against checked-in upstream notices. Metadata is not a legal review. The
  index identifies crates needing further review and can include build and test
  dependencies. See [third-party licenses and provenance](third-party-licenses.md)
  for the remaining unresolved items and the embedded English dictionary.
- The bundled Noto fonts declare SIL Open Font License 1.1 in their metadata.
  The package includes `assets/fonts/OFL.txt` and `NOTICE.txt`.
- The package includes version-specific reference notices for ONNX Runtime
  1.31.0 and DirectML 1.15.4, and records native binary versions and hashes.
  Verify that these cover the **exact binaries and distributor bundle** shipped,
  including any NVIDIA provider dependencies; a DirectML hash mismatch triggers
  a packaging warning.
- Models are downloaded separately and are not in the portable ZIP:
  - [Hayai Inpaint Nano](https://huggingface.co/JustANormalTinkerer/hayai-inpaint-nano)
    and [Manga-Bubble-YOLO](https://huggingface.co/Kiuyha/Manga-Bubble-YOLO)
    currently display Apache-2.0 in their model cards. Verify the exact pinned
    files, upstream components, and dataset terms independently.
  - The [Manga-OCR ONNX conversion](https://huggingface.co/l0wgear/manga-ocr-2025-onnx)
    and [manga109_yolo](https://huggingface.co/deepghs/manga109_yolo) model
    pages did not show a license declaration during this review. Their rights
    and the applicable model/dataset terms remain **unresolved**; check with
    the maintainers before relying on them for distribution or commercial use.
  - PP-OCR files are downloaded from [oar-ocr releases](https://github.com/GreatV/oar-ocr/releases).
    The repository's [code license](https://github.com/GreatV/oar-ocr/blob/main/LICENSE)
    should not be assumed to settle licensing for each exported model file.
- The no-key Google translation integration uses a web endpoint. Confirm the
  provider's current terms and suitability for the intended use; it may change
  or impose rate limits independently of KTranslator.

## Before distributing a build

- [ ] Complete the missing crate, font, native binary, model, and service terms review.
- [ ] Verify the exact SCOWL constituents and required notices for the bundled English dictionary.
- [ ] Verify the Word Ninja model's data and upstream code provenance and terms.
- [ ] Provide corresponding source and build instructions for the exact GPL release, including any `KTRANSLATOR_BUILD_VERSION` override used during the build.
- [ ] Record authoritative model download hashes and verify the exact files before release.
- [ ] Test the portable ZIP on a clean Windows installation without Rust or the
      developer's model/config folders. Install the applicable
      [Microsoft Visual C++ Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)
      if the required runtime is absent.
- [ ] Test representative NVIDIA, AMD and Intel hardware and CPU fallback;
      CUDA/TensorRT need compatible vendor drivers and libraries separately.
- [ ] Exercise GDI, DXGI and WGC, multiple monitors/DPI, each graphics backend,
      overlay, tray, model download failures and settings/history recovery.
- [ ] Run a long translation session and record latency, memory, GPU use,
      OCR accuracy and observed failures using authorized test material.
- [ ] Decide on signing, versioning, update distribution, support and privacy
      documentation. The local artifact is not signed by this project.
- [ ] Verify CI results after pushing the workflow; a locally created workflow
      has not itself run on GitHub-hosted runners.

When sharing diagnostic output, review it for text captured from the screen,
paths and other personal information. Do not include API keys or private history.
