# Third-party licenses and provenance

This inventory documents the source and notices identified for this project as of
2026-12-14. It is not a determination that all distribution rights are cleared.
Recheck the exact artifacts, their dependencies, and their terms for each release.

## Project and original artwork

KTranslator is distributed under [GPL-3.0](../LICENSE). The project owner
confirmed that they created and have the right to use `assets/icons/icon.png`
and `assets/icons/background.png`. The application icon is embedded in the
Windows executable. Other components retain their own terms below.

## Rust dependencies

The Windows package contains `third-party/INDEX.md`, generated from the locked
Cargo metadata, and the license files found in the corresponding downloaded
crates. The inventory includes some build and test dependencies in addition to
runtime dependencies. For crates omitting a license file, the packaging script
can use the checked-in upstream files only when the crate name, version,
`.cargo_vcs_info.json` revision and license file checksum all match
`licenses/crate-overrides.json`. `licenses/sources.json` records the source and
SHA-256 of each checked-in notice. For dual-licensed components, a provided MIT
or Apache-2.0 notice records one applicable licensing option.

At the time of this review, license files were still absent from the published
crates for `fxhash` 0.2.1, `hexf-parse` 0.2.1, and `simd_helpers` 0.1.0.
Their Cargo license expressions are declarations, not independently verified
upstream notice files. The official CC0 text is included as a reference for
`hexf-parse`, which declares CC0-1.0; it does not establish provenance of the
crate's exact contents. Review any new missing entries after dependency changes.

`whatlang` 0.18.0 is used for offline language identification. The published
crate omits its MIT license file, so the notice from upstream revision
`584009bbdbd715681fc1c144ac986814104bedbc` is included via the verified
`licenses/crate-overrides.json` entry.

## Bundled fonts and artwork

Noto fonts are distributed with their copyright notice and SIL OFL 1.1 text in
`assets/fonts/NOTICE.txt` and `assets/fonts/OFL.txt`. Some Rust dependencies may
include additional font notices in the generated dependency inventory.

## English frequency dictionary embedded in the executable

`data/frequency_dictionary_en_82_765.txt` matches the SHA-256 of the
[SymSpell frequency dictionary at revision 6b8efd7](https://github.com/wolfgarbe/SymSpell/blob/6b8efd7d5053b68013e0193357a79011aa648ce2/SymSpell/frequency_dictionary_en_82_765.txt):
`c604e1121e398ae7c7fbf777f11e0a0f2fa66eda932cb9fba1321466cf3acd7b`.
It is included unchanged in this repository. SymSpell attributes the source
frequencies to [Google Books Ngram data](http://storage.googleapis.com/books/ngrams/books/datasetsv2.html)
and the word list to [SCOWL](https://wordlist.aspell.net/scowl_v1-readme/),
intersected, filtered and truncated by SymSpell's author. SymSpell's README
links the Ngram data to [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
The repository MIT notice and CC BY 3.0 text are reproduced in `licenses/data`.

SCOWL itself incorporates contributions under several notices. The precise
SCOWL edition and constituent lists used to build this SymSpell dictionary have
not been established, so the complete upstream attribution and applicable
terms **remain to be verified**; the SymSpell repository's MIT license alone
must not be treated as resolving those data rights. See the linked SCOWL README.

## Kaggle English word frequency data

`data/kaggle-english-word-frequency.csv` is embedded in the executable. It is
the `unigram_freq.csv` file from Rachel Tatman's [English Word Frequency dataset](https://www.kaggle.com/datasets/rtatman/english-word-frequency),
which describes counts derived from the Google Web Trillion Word Corpus.
Its SHA-256 is `91beb1a99fd8b0c38f0c4e6f6dd61219a8b8dd40806a73000a0219cdfc1811b1`.
The dataset description identifies an MIT license for the generation code.
The terms for redistribution of the frequency data itself have not been
independently established and should be checked before distributing a build.

## Word Ninja embedded word list

The `wordninja` 0.1.0 Rust crate embeds `wordninja_words.txt` in the binary and
describes itself as a port of [Word Ninja by Derek Anderson](https://github.com/keredson/wordninja).
The original project's MIT notice is included in `licenses/data`, in addition
to the Rust crate's own notice in the generated dependency inventory. The
original project describes its model as based on English Wikipedia unigram
frequencies and credits an [answer by Generic Human](https://stackoverflow.com/a/11642687/2449774).
The exact source and terms of the embedded list, any code derived from that
answer, and any corresponding attribution or compatibility requirements have
not been independently established and require review before distribution.

## Windows native binaries

The package contains `third-party/NATIVE-BINARIES.md` with file versions and
SHA-256 values of the actual DLLs. It includes these reference notices:

- Microsoft ONNX Runtime [v1.31.0 license](https://github.com/microsoft/onnxruntime/blob/v1.31.0/LICENSE)
  and [third-party notices](https://github.com/microsoft/onnxruntime/blob/v1.31.0/ThirdPartyNotices.txt).
  The inspected build uses the `ort-sys` distributor's ONNX Runtime 1.31.0
  bundle. Verify notices for that exact redistributed bundle and optional GPU
  provider dependencies; upstream notices alone may not cover additions.
- Microsoft.AI.DirectML [1.15.4 NuGet package](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4),
  including its software license, code license and third-party notices. The
  audited local `DirectML.dll` matches the official x64 DLL byte for byte
  (SHA-256 `9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1`).
  A different DLL requires its own corresponding terms. The packaging script
  warns if the packaged file differs from this audited hash.

The checked-in notices are version-specific, not a blanket license for future
or externally supplied binaries. NVIDIA CUDA/TensorRT libraries or drivers are
not necessarily included in the package; review the terms of any that are
separately supplied or distributed.

## Downloaded models and model support files

Models and associated dictionaries are downloaded separately and are not part
of the portable ZIP. Their source files are specified in
`src/infrastructure/asset_download_manager.rs` and `src/core/settings/enums.rs`.
Repositories using `main` can change independently of KTranslator.

| Component | Source and current evidence | Status |
| --- | --- | --- |
| Hayai Inpaint Nano | [Pinned model repository](https://huggingface.co/JustANormalTinkerer/hayai-inpaint-nano/tree/85164ed9a23febf7d17ac8a303b89acf78262764) | Model card declares Apache-2.0. Review its cited components and datasets independently. |
| Comic Text and Bubble Detector V4-S INT8 | [Pinned model repository](https://huggingface.co/ogkalu/comic-text-and-bubble-detector/tree/16e8a622f91fabc6b5b65c96d32d1183f8843546) | Model card declares Apache-2.0. Review the training datasets and exact model artifact independently. |
| Manga Bubble YOLO (YOLO26n / YOLO26s) | [Model repository](https://huggingface.co/Kiuyha/Manga-Bubble-YOLO) | Model card declares Apache-2.0; Nano download uses `main`, while Small is pinned to `fb64650`. Review the exact revisions and cited datasets. |
| Manga-OCR ONNX, tokenizer and configuration | [ONNX conversion](https://huggingface.co/l0wgear/manga-ocr-2025-onnx) | Conversion page did not declare a license at review. Its upstream [Manga-OCR](https://huggingface.co/kha-white/manga-ocr-base) and [2025 model](https://huggingface.co/jzhang533/manga-ocr-base-2025) list Apache-2.0, but that does not establish terms for every conversion artifact. |
| Manga109 YOLO | [Model repository](https://huggingface.co/deepghs/manga109_yolo) | No model license declaration was identified; exact model rights remain unresolved. |
| PP-OCRv6 detection, recognition and dictionary | [oar-ocr v0.7.0 release](https://github.com/GreatV/oar-ocr/releases/tag/v0.7.0) | The [model documentation](https://github.com/GreatV/oar-ocr/blob/main/docs/models.md) identifies PaddleOCR upstream models. Confirm the license and provenance of each distributed ONNX conversion and dictionary. |
| PP-OCRv5 Korean, Thai, Latin and Cyrillic recognition models and dictionaries | [oar-ocr v0.3.0 release](https://github.com/GreatV/oar-ocr/releases/tag/v0.3.0) | Confirm the license and provenance of each conversion and dictionary. The [PaddleOCR project](https://github.com/PaddlePaddle/PaddleOCR) and some upstream model cards declare Apache-2.0; do not assume this settles every export. |

Model card declarations are not verification of every training dataset or
third-party component. For example, the [Manga109-s dataset](https://huggingface.co/datasets/hal-utokyo/Manga109-s)
has its own terms. Dataset terms and model-weight terms should be reviewed
separately. Do not represent unconfirmed items above as cleared.

## Translation services

When enabled, translation providers receive text according to their own terms
and privacy policies. In particular, the no-key Google integration uses a web
endpoint; verify its current suitability and terms rather than assuming an API
license or service guarantee. The other supported services are Gemini, Groq,
Claude, DeepSeek, DeepL, Azure OpenAI, OpenAI-compatible providers, Ollama and
LM Studio. The selected provider, its deployment and current terms determine
how data is handled.
