# KTranslator

โปรแกรมแปลข้อความบนหน้าจอสำหรับ Windows จับภาพพื้นที่ที่เลือก อ่านข้อความด้วย OCR และแสดงคำแปลใน overlay หรือหน้าต่างแยก

A Windows screen translator that captures a selected region, recognizes text with OCR, and displays translations in an overlay or a separate window.

[ภาษาไทย](#thai) · [English](#english) · [Build from source](#build) · [License](#license)

<p align="center">
  <img src="https://github.com/user-attachments/assets/1c98df65-9ddb-4c00-9d6d-74b20c826134" alt="KTranslator application banner" width="100%">
</p>

<a id="thai"></a>
## ภาษาไทย

### ความสามารถ

- **แปลพื้นที่บนหน้าจอ:** เลือกพื้นที่จากเกม มังงะ เอกสาร หรือโปรแกรมอื่น แล้วแสดงคำแปลทับภาพหรืออ่านใน Popup
- **เลือก OCR ตามการใช้งาน:** รองรับ Windows OCR, Built-in PaddleOCR และ MangaOCR โดยตั้งค่าแยกสำหรับโหมด Game, Manga และ Document
- **ปรับแต่ง overlay:** ตั้งค่าขนาด สี ขอบตัวอักษร การจัดแนว และตำแหน่งคำแปล พร้อมการจัดรูปภาษาไทย
- **ลบข้อความต้นฉบับ:** เลือกสีพื้นเอง ใช้สีจากภาพ หรือใช้ Adaptive Inpaint ร่วมกับ Hayai และ Classic
- **เลือกบริการแปล:** รองรับ Google Translate, Gemini, Groq, Claude, DeepSeek, DeepL, Azure OpenAI, OpenAI-compatible API, Ollama และ LM Studio
- **ปรับประสิทธิภาพ:** เลือกวิธีจับภาพ GDI, DXGI หรือ Windows Graphics Capture และเลือก CPU, DirectML, CUDA หรือ TensorRT ตามอุปกรณ์ที่รองรับ

### เริ่มต้นใช้งาน

1. เปิด KTranslator บน Windows หากมีไฟล์ที่เผยแพร่ สามารถดาวน์โหลดได้จากหน้า [Releases](https://github.com/SupawitKaennak/KTranslator/releases) หรือ [สร้างจากซอร์ส](#build)
2. ไปที่ **Settings → AI Provider & API** เลือกบริการแปลและใส่ข้อมูลที่จำเป็น Google Translate ใช้ได้โดยไม่ต้องใส่ API key
3. ไปที่ **Settings → OCR System** เลือกโหมดและเอนจิน OCR ดาวน์โหลดโมเดลหากโปรแกรมแจ้งว่ายังไม่มี สำหรับมังงะให้เริ่มจาก **Manga/Comic**
4. ในหน้าหลัก เลือกจอและพื้นที่ด้วย **Select Area** ตั้งค่าภาษาต้นฉบับและปลายทาง แล้วกด **Start Translate**
5. เปิด **Overlay Mode** เพื่อแสดงคำแปลบนภาพ หรือเลือก **Open Popup** เพื่อดูข้อความแยก

### OCR และการจัดวางข้อความ

Windows OCR ใช้ชุดภาษา OCR ที่ติดตั้งใน Windows ส่วน PaddleOCR และ MangaOCR ดาวน์โหลดโมเดลได้จากหน้า OCR System โดย PaddleOCR มีชุดหลายภาษาและชุดเฉพาะภาษาให้เลือก

เปิด **Smart Text Grouping** ใน **Text Cleaning** เพื่อรวมบรรทัดที่น่าจะเป็นข้อความเดียวกันก่อนแปล หรือปิดเพื่อแปลแยกแต่ละบรรทัด ค่า Text Layout Analysis Heuristics ใช้ปรับระยะการรวมเมื่อเปิดการจัดกลุ่ม

ใน **Display Settings** เปิด **Auto-fit font size** และ **Keep source text position** เพื่อจัดคำแปลใกล้ตำแหน่งที่ OCR ตรวจพบ หากคำแปลยาวเกินพื้นที่ อาจแสดงไม่ครบใน overlay; สามารถดูคำแปลเต็มใน Popup ได้

### Adaptive Inpaint

เลือก **Adaptive Inpaint (Hayai + Classic)** ใน **Display Settings** และกด **Download Hayai** หากยังไม่มีโมเดล โปรแกรมใช้ mask จากสีของข้อความ แสดงผลซ่อมแบบเร็วเมื่อพื้นเหมาะสม และใช้ Hayai ซ่อมพื้นที่ที่รองรับ

คุณภาพขึ้นอยู่กับ OCR, mask และภาพต้นฉบับ โดยข้อความอาจเหลือบางส่วนหรือเส้นภาพใกล้เคียงอาจได้รับผลกระทบได้ หน้า Display Settings แสดงสถานะ ข้อผิดพลาด และปุ่ม **Retry inpainting**

### เคล็ดลับและข้อจำกัด

- ถ้า OCR อ่านไม่ครบ ให้ลองเลือกพื้นที่เล็กลง ซูมข้อความต้นฉบับ หรือเลือกชุดภาษา OCR ให้ตรงกับภาพ ตรวจข้อความที่อ่านได้ใน **Settings → Debugging**
- สำหรับ PaddleOCR ภาพขนาดใหญ่จะถูกย่อในขั้นตรวจตำแหน่งข้อความ การเพิ่ม upscale จึงไม่ได้ช่วยเสมอไป และภาพก่อนหรือหลังประมวลผลต้องไม่เกิน 32 ล้านพิกเซล
- หาก overlay ถูกจับกลับเข้าไปแปลซ้ำเมื่อใช้ DXGI หรือ WGC ให้ตรวจ **Screenshot Mode (Allow Snip)** ในหน้า General
- การใช้บริการแปลออนไลน์จะส่งข้อความที่ OCR อ่านได้ไปยังผู้ให้บริการที่เลือก การใช้ OCR และโมเดลในเครื่องร่วมกับ Ollama หรือ LM Studio ต้องติดตั้งและตั้งค่าบริการในเครื่องก่อน

<a id="english"></a>
## English

KTranslator is a Windows screen translation application written in Rust. It uses egui for its interface and Windows OCR or ONNX models to recognize text before sending it to the selected translation provider.

### Capabilities
- **Region-Based Capture**: Users can draw bounding boxes on the screen to specify the capture area. These boxes can be resized and moved in real time. The software includes an Overlay Mode to render translated text directly over the original screen contents.
- **OCR engines**: Select Windows OCR, Built-in PaddleOCR, or MangaOCR separately for Game, Manga/Comic, and Document modes.
  - **Windows OCR** uses the Windows recognition API and the OCR language packs installed on the device.
  - **Built-in PaddleOCR** runs PP-OCRv6 detection with either PP-OCRv6 multilingual recognition or language-specific PP-OCRv5 recognition through ONNX Runtime.
  - **MangaOCR** uses ONNX models for Japanese text, including vertical writing.
- **Text detection and layout**: Settings > OCR System > Advanced Text Detection offers **None (Full Frame)** and **YOLO Speech Bubble**. If YOLO finds no regions, OCR runs on the full area. Enable **Smart Text Grouping** in Text Cleaning to group OCR lines before translation, or disable it to translate individual OCR lines. Layout heuristics are disabled while grouping is off, but their values are retained. Manga has a separate grouping toggle from Game/Document. With Manga + YOLO, detected bubbles define groups and distance settings apply when no bubble is found. Results depend on OCR and detection quality.
- **Source-language detection**: When Auto Detect is selected, the application tries to identify the language from the OCR text and engine hints. Windows OCR considers the installed OCR language packs. If the language remains uncertain, detection is left to the translation provider.
- **Hardware acceleration**: Performance Tuning offers CPU, DirectML, CUDA, and TensorRT backends, subject to compatible hardware and runtime libraries.
- **Capture methods**: Select GDI, DXGI Desktop Duplication, or Windows Graphics Capture (WGC) in Settings > General for translation. The area picker uses a separate GDI snapshot. DXGI and WGC require a supported Windows environment and report errors when unavailable. Windows may show a capture border or indicator while WGC is active. With Allow Snip enabled, DXGI/WGC may capture the visible overlay and translate it again; disable Allow Snip to exclude the overlay from capture.
- **Image processing and performance**: The preview runs in the background and updates when the image or settings change. Start with x1 or x2 upscale and use x4 for very small text. OCR source and processed images are limited to 32 million pixels; reduce the region size or upscale if necessary.
- **Text Processing**:
  - Garbage Filtering: Removes repeating characters, empty lines, and excessive symbolic characters before passing text to the translator.
  - Japanese Normalization: Optionally converts half-width kana to full width. Furigana removal only removes parenthesized kana; it does not detect separate reading glyphs.
  - Simplified/Traditional Chinese conversion uses an internal character mapping, so unmapped or context-dependent conversions may be incomplete.
  - Thai Word Wrap: Adds line-break opportunities while attempting to keep vowels and tone marks with the relevant characters in the overlay.
  - English Word Segmentation: Uses the wordninja algorithm to split combined character sequences into distinct words.
- **Translation Providers**:
  - Google Translate: Sends HTTP requests to the Google Translate service.
  - Gemini API: Connects using API keys from Google AI Studio.
  - Groq API: Connects to Llama or Gemma inference endpoints via Groq.
  - Claude (Anthropic): Leverages the Claude models for translation.
  - DeepSeek API: Integrates with DeepSeek's high-performance LLMs.
  - DeepL API: Directly uses Neural Machine Translation for swift, straightforward translations.
  - Ollama / LM Studio: Target locally hosted servers for offline language model execution.
  - Azure OpenAI: Enterprise-grade translation endpoint integration via Microsoft Azure.
  - OpenAI / Custom: Sends requests to APIs implementing the OpenAI interface format, such as OpenRouter.
- **Management and configuration**:
  - Changing a provider, model, or translation style invalidates old results and reprocesses the region. Google Translate and DeepL do not support AI prompts or LLM OCR correction.
  - OCR pauses while models are installed. New files are staged before replacing installed files, so a failed download preserves the existing models.
  - In-memory frame, text, and block caches reuse matching translations. Cache counts and a clear action are available in Performance Tuning.
  - Configure overlay colors, font size, padding, and alignment, or use Auto Inpaint to sample background colors around the text.
  - The experimental **Follow source text angle** option in Display Settings aligns translations with tilted text detected by Built-in PaddleOCR or Windows OCR. Full Frame with Deskew disabled is recommended. Windows OCR reports one angle per image; MangaOCR does not provide angle data. Perspective is approximated from OCR geometry; uncertain regions and text that will not fit use the regular layout.
  - **Auto-fit font size** uses the OCR text size and available area; the Font Size slider sets the maximum. Text that cannot fit may be shown with `…`; the full translation remains available in the popup.

### Installation and Setup
1. **Choose OCR and install models**:
   - Go to Settings > OCR System, select Game, Manga/Comic, or Document mode, and choose an OCR engine for that mode.
   - Windows OCR uses the OCR language packs installed in Windows. MangaOCR and Built-in PaddleOCR require models downloaded from the settings page; select the PaddleOCR language suite first.
   - The multilingual PP-OCRv6 Small model supports Chinese, Japanese, English, and 46 Latin-script languages. For Thai, Korean, and Cyrillic text, select the corresponding PP-OCRv5 recognition model.
   - To use YOLO Speech Bubble, select it under Advanced Text Detection and use Download if the model is missing.
   - The application downloads model files directly into `models/` next to the executable, for example `models/manga-ocr/`, `models/ppocr/<model-suite>/`, and `models/bubble-yolo/`. No manual ZIP extraction is required.
2. **GPU Execution**:
   - To utilize an NVIDIA GPU, install the latest graphics drivers and the [CUDA Toolkit](https://developer.nvidia.com/cuda-downloads).
   - Using TensorRT requires additional dependency configurations in the ONNX environment.
   - Select CPU or DirectML in Performance Tuning when not using CUDA or TensorRT.
3. **API Credentials Setup**:
   - Select a provider and enter API credentials in Settings > AI Provider & API:
     - Google Translate: Operates without a key.
     - Gemini: Obtain an API key from [Google AI Studio](https://aistudio.google.com/).
     - Groq: Obtain an API key from [Groq Console](https://console.groq.com/).
     - Claude: Obtain an API key from [Anthropic Console](https://console.anthropic.com/).
     - DeepSeek: Obtain an API key from [DeepSeek Platform](https://platform.deepseek.com/).
     - DeepL: Obtain an API key from [DeepL Pro API](https://www.deepl.com/pro-api).
     - Ollama / LM Studio: Download and run locally, then point to the local URL.
     - Azure OpenAI: Configure the Deployment Name, API Version, and Endpoint via Azure Portal.
     - OpenAI / Custom: Obtain an API key from [OpenAI Platform](https://platform.openai.com/) or [OpenRouter](https://openrouter.ai/).

### Getting started

1. Launch KTranslator on Windows. If a packaged build is available, download it from [Releases](https://github.com/SupawitKaennak/KTranslator/releases), or [build from source](#build).
2. Open **Settings → AI Provider & API**, select a translation provider, and enter any required credentials. Google Translate does not require an API key.
3. In **Settings → OCR System**, select a mode and OCR engine, then download its models if prompted. For manga, start with **Manga/Comic**.
4. On the main window, select a display and capture region with **Select Area**, choose source and target languages, and click **Start Translate**.
5. Enable **Overlay Mode** to place translations over the image, or choose **Open Popup** to read them separately.

### OCR and text placement

Windows OCR uses the OCR language packs installed in Windows. PaddleOCR and MangaOCR models can be downloaded from OCR System; PaddleOCR offers multilingual and language-specific model suites.

Enable **Smart Text Grouping** in **Text Cleaning** to combine related OCR lines before translation, or disable it to translate lines individually. Text Layout Analysis Heuristics controls merging distances when grouping is enabled.

In **Display Settings**, enable **Auto-fit font size** and **Keep source text position** to place translations near the detected text. A translation that does not fit may be truncated in the overlay; its full text remains available in the popup.

### Adaptive Inpaint

Select **Adaptive Inpaint (Hayai + Classic)** in **Display Settings**, then use **Download Hayai** if the model is missing. The application builds a color-based text mask, provides a fast repair on suitable backgrounds, and uses Hayai for supported regions.

Results depend on OCR, masks, and the source image. Some original text may remain, or nearby artwork may be affected. Display Settings shows progress and errors and provides **Retry inpainting**.

### Tips and limitations

- If OCR misses text, try a smaller capture region, zoom in on the source, or select the appropriate OCR language suite. Inspect recognized text in **Settings → Debugging**.
- PaddleOCR downsizes large images for text detection, so increasing upscale does not always improve detection. Source and processed OCR images are each limited to 32 million pixels.
- If the overlay is captured and translated again with DXGI or WGC, check **Screenshot Mode (Allow Snip)** in General.
- Online translation providers receive the text recognized by OCR. Using local OCR and inpainting with Ollama or LM Studio requires a configured local service and models.

<a id="models"></a>
## Models / โมเดล

Models can be downloaded from the application. They are stored in a `models/` directory beside the executable, or in an existing working-directory model folder when applicable.

ดาวน์โหลดโมเดลได้จากในโปรแกรม โดยปกติจะอยู่ในโฟลเดอร์ `models/` ข้างไฟล์โปรแกรม หรือใช้โฟลเดอร์โมเดลที่มีอยู่ใน working directory

~~~text
models/
├── ppocr/<model-suite>/     PaddleOCR
├── manga-ocr/               MangaOCR
├── bubble-yolo/             YOLO Speech Bubble
└── hayai/                   Hayai Inpaint Nano
~~~

The Hayai model file is `models/hayai/hayai-inpaint-nano.onnx`.

<a id="build"></a>
## Build from source / สร้างจากซอร์ส

Install Rust with the Windows MSVC toolchain and the MSVC C++ build tools. The first build may require internet access to download dependencies and ONNX Runtime.

ติดตั้ง Rust พร้อม Windows MSVC toolchain และ MSVC C++ build tools การ build ครั้งแรกอาจต้องใช้อินเทอร์เน็ตเพื่อดาวน์โหลด dependencies และ ONNX Runtime

~~~powershell
cargo build --release
```

The executable is written to `target/release/ktranslator.exe`. You can also use `cargo run --release` to build and launch it. The first build may need an internet connection to download dependencies and ONNX Runtime.

---

### Tech Stack
- **Language:** Rust (edition 2024)
- **UI Framework:** egui
- **ML Runtime:** ONNX Runtime (ort) with CUDA, TensorRT, and DirectML support
- **OCR:** Windows OCR, Manga-OCR, and PP-OCRv6 / PP-OCRv5
- **NLP:** wordninja, Thai word segmentation logic

### โครงการและข้อมูลอ้างอิงที่ใช้งาน (References)
โปรแกรม KTranslator มีการเรียกใช้ชุดข้อมูล เครื่องมือ และโมเดลจากโครงการต่อไปนี้:
- **egui / eframe**: เฟรมเวิร์กสำหรับสร้างอินเตอร์เฟซผู้ใช้เขียนด้วยภาษา Rust พัฒนาโดย Emil Ernerfeldt
- **ONNX Runtime (ort crate)**: รันไทม์ข้ามแพลตฟอร์มสำหรับรันโมเดลปัญญาประดิษฐ์ พัฒนาโดย Microsoft
- **PaddleOCR**: ชุดโมเดลตรวจจับและจำแนกอักษร พัฒนาโดย PaddlePaddle (Baidu)
- **oar-ocr**: ไลบรารี Rust สำหรับรันกระบวนการ PaddleOCR ด้วย ONNX Runtime
- **Manga-OCR**: โมเดลสแกนตัวหนังสือภาษาญี่ปุ่น พัฒนาโดย **kha-white** (แปลงเป็นเวอร์ชัน ONNX โดย **l0wgear**) อ้างอิงชุดข้อมูลโครงสร้างจากโครงการ Manga109
- **wordninja**: โค้ดสำหรับแยกคำภาษาอังกฤษประมวลผลจากความถี่คำใน Wikipedia พัฒนาโดย Derek Anderson
- **screenshots**: ไลบรารีสำหรับตรวจสอบจอและจับภาพด้วย GDI
- **windows-capture**: ไลบรารีสำหรับ Windows Graphics Capture

### References and Acknowledgements
KTranslator utilizes tools, models, and libraries from the following projects:
- **egui / eframe**: Graphical user interface framework for Rust, created by Emil Ernerfeldt.
- **ONNX Runtime (ort crate)**: A cross-platform machine learning accelerator developed by Microsoft.
- **PaddleOCR**: Deep learning optical character recognition toolkits developed by PaddlePaddle (Baidu).
- **oar-ocr**: A Rust library used to run the PaddleOCR pipeline with ONNX Runtime.
- **Manga-OCR**: A Japanese OCR model developed by **kha-white** (converted to ONNX by **l0wgear**), utilizing datasets from the Manga109 project.
- **wordninja**: An English text segmenter based on Wikipedia unigram frequencies, developed by Derek Anderson.
- **screenshots**: Display enumeration and GDI capture.
- **windows-capture**: Windows Graphics Capture integration.

### License
Copyright (c) 2026 Supawit Kaennak [GPL v3.0](LICENSE). All rights reserved.
