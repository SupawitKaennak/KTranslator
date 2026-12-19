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
- **พื้นหลังคำแปล:** เลือกสีพื้นเอง ใช้สีจากภาพ เบลอพื้นหลัง หรือใช้ Adaptive Inpaint ร่วมกับ Hayai และ Classic
- **เลือกบริการแปล:** รองรับ Google Translate, Gemini, Groq, Claude, DeepSeek, DeepL, Azure OpenAI, OpenAI-compatible API, Ollama และ LM Studio
- **ปรับประสิทธิภาพ:** เลือกวิธีจับภาพ GDI, DXGI หรือ Windows Graphics Capture และเลือก CPU, DirectML, CUDA หรือ TensorRT ตามอุปกรณ์ที่รองรับ
- **กราฟิกหน้าต่างและ overlay:** เลือก Auto, Vulkan, DirectX 12 หรือ OpenGL ใน Performance Tuning และเปิดโปรแกรมใหม่เพื่อใช้ค่า หากไม่พบอุปกรณ์ที่รองรับตัวเลือก โปรแกรมจะเลือก backend ที่รองรับแทน

เมื่อใช้ DirectX 12 หรือ OpenGL สามารถลากภายใน Show Frame เพื่อย้ายพื้นที่ หรือลากที่มุมเพื่อปรับขนาด โดยกรอบจะแสดงพื้นโปร่งแสงเมื่อชี้เมาส์เข้าไป

### เริ่มต้นใช้งาน

1. เปิด KTranslator บน Windows หากมีไฟล์ที่เผยแพร่ สามารถดาวน์โหลดได้จากหน้า [Releases](https://github.com/SupawitKaennak/KTranslator/releases) หรือ [สร้างจากซอร์ส](#build)
2. ไปที่ **Settings → AI Provider & API** เลือกบริการแปลและใส่ข้อมูลที่จำเป็น Google Translate ใช้ได้โดยไม่ต้องใส่ API key
3. ไปที่ **Settings → OCR System** เลือกโหมด เอนจิน OCR และชุดภาษา แล้วดาวน์โหลดโมเดลหากโปรแกรมแจ้งว่ายังไม่มี
4. ในหน้าหลัก เลือกจอและพื้นที่ด้วย **Select Area** ตั้งค่าภาษาต้นฉบับและปลายทาง แล้วกด **Start Translate**
5. เปิด **Overlay Mode** เพื่อแสดงคำแปลบนภาพ หรือเลือก **Open Popup** เพื่อดูข้อความแยก

เปลี่ยนภาษาหน้าจอได้ที่ **Settings → General → UI Language** โดยเลือกภาษาไทย ภาษาอังกฤษ หรือใช้ภาษาระบบ รายละเอียดข้อผิดพลาดที่ Windows หรือผู้ให้บริการแปลส่งมาอาจยังเป็นภาษาต้นฉบับ

### OCR และการจัดวางข้อความ

Windows OCR ใช้ชุดภาษา OCR ที่ติดตั้งใน Windows ส่วน PaddleOCR และ MangaOCR ดาวน์โหลดโมเดลได้จากหน้า OCR System โดย PaddleOCR มีชุดหลายภาษาและชุดเฉพาะภาษาให้เลือก

หากเลือก CUDA ต้องติดตั้ง CUDA และ cuDNN ที่เข้ากันได้ รวมถึง CUDA execution provider ของ ONNX Runtime บน Windows เมื่อกำหนด `CUDA_PATH` โปรแกรมจะค้นหา cuDNN จากตำแหน่งติดตั้งมาตรฐานหรือ `CUDNN_PATH` และเพิ่มเส้นทางให้เฉพาะโปรเซสของโปรแกรม หากใช้ตำแหน่งอื่นให้เพิ่มโฟลเดอร์ DLL ใน PATH หรือเลือก DirectML แทน

เมื่อเลือกภาษาต้นฉบับเป็น **Auto Detect** โปรแกรมประเมินภาษาจากข้อความ OCR แบบออฟไลน์ และ Google Translate กับ DeepL จะตรวจภาษาของข้อความที่ส่งไปด้วยตนเอง ข้อความสั้นหรือหลายภาษาปะปนอาจระบุภาษาไม่ได้แน่นอน ทั้งนี้ Auto Detect ไม่ได้ติดตั้งชุดภาษา OCR อัตโนมัติ: Windows OCR ต้องมีชุดภาษาที่ตรง และ PaddleOCR ต้องเลือกโมเดลที่รองรับภาษานั้นก่อน

ใน **OCR System → Text Detector** สามารถเลือก **Comic Text & Bubble (ogkalu)** และดาวน์โหลดโมเดล V4-S INT8 ได้ โมเดลช่วยค้นหากรอบคำพูดและบริเวณข้อความก่อนส่งให้ OCR อ่าน บางข้อความอาจตรวจไม่พบ หากผลไม่ครบให้ลองเลือก `None` เพื่ออ่านเต็มพื้นที่

เปิด **Smart Text Grouping** ใน **Text Cleaning** เพื่อรวมบรรทัดที่น่าจะเป็นข้อความเดียวกันก่อนแปล หรือปิดเพื่อแปลแยกแต่ละบรรทัด ค่า Text Layout Analysis Heuristics ใช้ปรับระยะการรวมเมื่อเปิดการจัดกลุ่ม

เมื่อใช้โหมด Manga โปรแกรมจะนำคำแปลที่อยู่ใน cache กลับมาแสดงตามตำแหน่ง OCR ล่าสุด และแสดงกลุ่มที่พบใน cache ระหว่างรอแปลกลุ่มใหม่ การใช้ซ้ำขึ้นอยู่กับผล OCR และการจัดกลุ่มที่ตรงกัน; โหมด Contextual Translation ไม่ใช้ cache แยกกลุ่ม

สำหรับข้อความเกมที่ทยอยปรากฏ เปิด **Wait for OCR text to stop changing** ใน **Performance Tuning** เพื่อรอให้ข้อความนิ่งก่อนแปล โดยตั้งระยะเวลาที่ข้อความต้องนิ่งและเวลารอสูงสุดได้ ตัวเลือกนี้ปิดเป็นค่าเริ่มต้น และอาจใช้ทรัพยากร OCR เพิ่มขึ้นเมื่อภาพเปลี่ยนบ่อย

ใน **Performance Tuning** ปรับช่วงจับภาพ การตรวจความนิ่ง การอัปเดตกรอบและ overlay ตลอดจนระยะรอก่อน retry ได้ ค่า 0 สำหรับช่วงเหล่านี้หมายถึงทำทันทีหรืออัปเดตต่อเนื่อง ส่วนเวลารอสูงสุด 0 หมายถึงไม่จำกัดเวลา ค่า 0 อาจเพิ่มการใช้ CPU/GPU และการ retry ทันทีอาจส่งคำขอจำนวนมากเมื่อบริการผิดพลาด

เลือกโปรไฟล์ Eco, Balanced, Performance หรือ Ultra เพื่อใช้ค่าจับภาพและเวลารอที่เหมาะสมกับแต่ละโปรไฟล์ ค่าเริ่มต้นของโปรแกรมใหม่คือ Balanced และยังปรับเป็น 0 ได้ด้วยตนเอง การเลือกโปรไฟล์จะตั้งช่วงจับภาพร่วมกันทุกพื้นที่ โดยเปลี่ยนกลับไปใช้ค่าแยกพื้นที่ได้ในกลุ่ม Capture & OCR

ใน **Text Cleaning** เลือกพจนานุกรมสำหรับ SymSpell ได้ทั้งชุดเดิมและชุด Kaggle การเลือกพจนานุกรม Kaggle อาจใช้เวลาโหลดครั้งแรก และการแก้คำผิดอาจเปลี่ยนชื่อเฉพาะหรือคำที่อ่านถูกแล้วได้ ปิด Spell Correction ได้เมื่อไม่ต้องการใช้งาน ส่วน Wordninja ใช้พจนานุกรมของตัวเอง

หากเพิ่มค่า minimum text length โปรแกรมอาจกรองคำสั้นก่อนรวมบรรทัด เช่น `WHY` ตรวจคำเตือนในหน้า Text Cleaning และลดค่าเมื่อคำสั้นหาย

ใน **Display Settings** เปิด **Auto-fit font size** และ **Keep source text position** เพื่อจัดคำแปลใกล้ตำแหน่งที่ OCR ตรวจพบ หากคำแปลยาวเกินพื้นที่ อาจแสดงไม่ครบใน overlay; สามารถดูคำแปลเต็มใน Popup ได้

### ประวัติคำแปล

ผลแปลที่จับคู่กับข้อความ OCR ได้จะบันทึกในเครื่องแยกตามคู่ภาษา เปิด **Settings → Dictionary & Rules → Translation History** เพื่อตรวจและแก้คำแปล กด **Save & use** เพื่ออนุมัติให้ใช้ซ้ำเมื่อข้อความตรงกัน หรือ **Save without reuse** เพื่อเก็บไว้โดยไม่ใช้ซ้ำ ระบบจะไม่ใช้ประวัติที่อนุมัติในโหมด Contextual Translation สามารถสำรองและนำเข้าประวัติได้ด้วยปุ่ม Import/Export history

การบันทึกประวัติเปิดอยู่เป็นค่าเริ่มต้น ปิดได้ที่ **Settings → General** เพื่อหยุดบันทึกรายการใหม่ รายการเดิมจะยังอยู่และรายการที่อนุมัติยังใช้ซ้ำได้จนกว่าจะลบเอง

กด **Approve all matching** เพื่ออนุมัติรายการที่ยังรอตรวจทั้งหมดซึ่งตรงกับคำค้น รวมถึงรายการที่ไม่ได้แสดงบนหน้าจอ หากช่องค้นหาว่างจะอนุมัติรายการที่รอตรวจทั้งหมด เปิด **Show approved entries** เพื่อดูรายการที่อนุมัติแล้ว

ใช้ **Delete** หรือเลือกหลายรายการแล้วกด **Delete selected** เพื่อลบรายการที่ไม่ต้องการ ใช้ **Clear all history** เพื่อล้างทั้งหมดพร้อมยืนยันอีกครั้ง ข้อความที่ลบจะไม่ถูกบันทึกใหม่จนกว่าจะเปิดโปรแกรมครั้งถัดไป และไฟล์ที่เคย Export ไว้จะไม่ถูกแก้ไข

### Adaptive Inpaint

ใน **Display Settings** เลือก **Blur Background** เพื่อเบลอภาพล่าสุดบริเวณคำแปลโดยไม่ต้องดาวน์โหลดโมเดล ข้อความเดิมอาจยังเห็นเป็นเงาจาง ๆ หากยังไม่มีภาพ พื้นจะโปร่งใสชั่วคราว

เลือก **Adaptive Inpaint (Hayai + Classic)** ใน **Display Settings** และกด **Download Hayai** หากยังไม่มีโมเดล โปรแกรมใช้ mask จากสีของข้อความ แสดงผลซ่อมแบบเร็วเมื่อพื้นเหมาะสม และใช้ Hayai ซ่อมพื้นที่ที่รองรับ

คุณภาพขึ้นอยู่กับ OCR, mask และภาพต้นฉบับ โดยข้อความอาจเหลือบางส่วนหรือเส้นภาพใกล้เคียงอาจได้รับผลกระทบได้ หน้า Display Settings แสดงสถานะ ข้อผิดพลาด และปุ่ม **Retry inpainting**

### เคล็ดลับและข้อจำกัด

- ถ้า OCR อ่านไม่ครบ ให้ลองเลือกพื้นที่เล็กลง ซูมข้อความต้นฉบับ หรือเลือกชุดภาษา OCR ให้ตรงกับภาพ ตรวจข้อความที่อ่านได้ใน **Settings → Debugging**
- สำหรับ PaddleOCR ภาพขนาดใหญ่จะถูกย่อในขั้นตรวจตำแหน่งข้อความ การเพิ่ม upscale จึงไม่ได้ช่วยเสมอไป และภาพก่อนหรือหลังประมวลผลต้องไม่เกิน 32 ล้านพิกเซล
- หาก overlay ถูกจับกลับเข้าไปแปลซ้ำเมื่อใช้ DXGI หรือ WGC ให้ตรวจ **Screenshot Mode (Allow Snip)** ในหน้า General
- การใช้บริการแปลออนไลน์จะส่งข้อความที่ OCR อ่านได้ไปยังผู้ให้บริการที่เลือก การใช้ OCR และโมเดลในเครื่องร่วมกับ Ollama หรือ LM Studio ต้องติดตั้งและตั้งค่าบริการในเครื่องก่อน

<a id="english"></a>
## English

### Features

- **Screen regions:** Capture text from games, manga, documents, and other applications; read translations in an overlay or popup.
- **OCR engines:** Choose Windows OCR, Built-in PaddleOCR, or MangaOCR independently for Game, Manga, and Document modes.
- **Customizable overlay:** Adjust text size, color, outline, alignment, and placement, with Thai text layout support.
- **Translation backgrounds:** Choose a manual color, sample the image, blur the background, or use Adaptive Inpaint with Hayai and Classic.
- **Translation providers:** Use Google Translate, Gemini, Groq, Claude, DeepSeek, DeepL, Azure OpenAI, an OpenAI-compatible API, Ollama, or LM Studio.
- **Capture and acceleration:** Select GDI, DXGI, or Windows Graphics Capture, and use CPU, DirectML, CUDA, or TensorRT when supported by your system.
- **Window and overlay graphics:** Choose Auto, Vulkan, DirectX 12, or OpenGL in Performance Tuning and restart the app. If the selected backend has no compatible adapter, a compatible backend is selected instead.

With DirectX 12 or OpenGL, drag inside Show Frame to move it or drag a corner to resize it. The frame displays a translucent background when hovered.

### Getting started

1. Launch KTranslator on Windows. If a packaged build is available, download it from [Releases](https://github.com/SupawitKaennak/KTranslator/releases), or [build from source](#build).
2. Open **Settings → AI Provider & API**, select a translation provider, and enter any required credentials. Google Translate does not require an API key.
3. In **Settings → OCR System**, select a mode, OCR engine and language suite, then download its models if prompted.
4. On the main window, select a display and capture region with **Select Area**, choose source and target languages, and click **Start Translate**.
5. Enable **Overlay Mode** to place translations over the image, or choose **Open Popup** to read them separately.

Change the interface language in **Settings → General → UI Language**. Thai, English, and system-language selection are supported. Error details supplied by Windows or translation providers may remain in their original language.

### OCR and text placement

Windows OCR uses the OCR language packs installed in Windows. PaddleOCR and MangaOCR models can be downloaded from OCR System; PaddleOCR offers multilingual and language-specific model suites.

CUDA requires compatible CUDA and cuDNN libraries and the ONNX Runtime CUDA execution provider. On Windows, when `CUDA_PATH` is set, the app looks for cuDNN in standard NVIDIA install locations or `CUDNN_PATH` and adds the directories to its own process PATH. For other locations, add the DLL directory to PATH or select DirectML instead.

With **Auto Detect** as the source, KTranslator estimates the OCR text language offline; Google Translate and DeepL perform their own detection for the text they receive. Short or mixed-language text can be ambiguous. Auto Detect does not install OCR languages: Windows OCR requires the corresponding language pack, and PaddleOCR requires a model that supports the source language.

For game dialogue that appears gradually, enable **Wait for OCR text to stop changing** in **Performance Tuning** to wait for stable text before translation. You can adjust the stability delay and maximum wait. This option is off by default and may use more OCR resources when the image changes frequently.

**Performance Tuning** also controls capture, stability rechecks, frame and overlay refresh, and error retry intervals. For intervals, 0 means immediate or continuous operation; a maximum wait of 0 means unlimited. Continuous operation can increase CPU/GPU use, and immediate retries may send many requests after errors.

Choose Eco, Balanced, Performance, or Ultra to apply the corresponding capture and timing settings. New installations use Balanced; intervals can still be set to 0 manually. A preset applies one capture interval to all regions; switch back to per-region intervals in Capture & OCR if preferred.

In Manga mode, cached translations are mapped to the latest OCR positions, and previously translated blocks can appear while new blocks are still being translated. Reuse depends on matching OCR text and grouping; Contextual Translation does not use the per-block cache.

Under **OCR System → Text Detector**, select **Comic Text & Bubble (ogkalu)** and download its V4-S INT8 model to locate speech bubbles and text before OCR. Detection can miss some text; try `None` to run OCR on the full region if needed.

Enable **Smart Text Grouping** in **Text Cleaning** to combine related OCR lines before translation, or disable it to translate lines individually. Text Layout Analysis Heuristics controls merging distances when grouping is enabled.

In **Text Cleaning**, SymSpell can use the original dictionary or the Kaggle dictionary. The Kaggle dictionary takes time to load on first use. Corrections can alter proper names or correct words, so disable Spell Correction when it is unsuitable. Wordninja uses its own dictionary.

A higher minimum text length can filter short OCR lines such as `WHY` before grouping. Check the warning in Text Cleaning and lower the value if short words disappear.

In **Display Settings**, enable **Auto-fit font size** and **Keep source text position** to place translations near the detected text. A translation that does not fit may be truncated in the overlay; its full text remains available in the popup.

### Translation history

Aligned OCR text and translations are saved locally by language pair. In **Settings → Dictionary & Rules → Translation History**, review or edit a result and select **Save & use** to reuse exact matches, or **Save without reuse** to keep it unapproved. Approved history is not reused in Contextual Translation mode. Use the history Import/Export buttons to back up or restore entries.

History recording is enabled by default. Turn it off in **Settings → General** to stop recording new entries. Existing records remain available, and approved matches can still be reused until deleted.

Select **Approve all matching** to approve all pending entries matching the search, including entries outside the visible list. An empty search approves every pending entry. Enable **Show approved entries** to review entries you have already approved.

Use **Delete** or select multiple entries and choose **Delete selected** to discard unwanted records. **Clear all history** removes all entries after confirmation. Deleted text is not recorded again until the app is restarted; existing exported backups are unchanged.

### Adaptive Inpaint

In **Display Settings**, select **Blur Background** to blur the latest captured image behind translations without downloading a model. Original text may remain faintly visible; the background remains transparent until a frame is available.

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

## Project structure / โครงสร้างโปรเจกต์

- `src/core/`: translation workflow, interfaces, settings types, and text processing.
- `src/adapters/`: capture, OCR, translation provider, and inpainting implementations.
- `src/infrastructure/`: settings and history persistence, model downloads, and OS services.
- `src/user_interface/`: application windows, overlay rendering, and user controls.
- `tests/`, `xtask/`, and `docs/`: test fixtures, build tooling, and release review notes.

The application connects these pieces at startup; the core workflow receives services through interfaces. การเชื่อมต่อส่วนต่าง ๆ ทำที่จุดเริ่มต้นโปรแกรม โดย workflow ใน core รับบริการผ่าน interface

<a id="build"></a>
## Build from source / สร้างจากซอร์ส

Install Rust with the Windows MSVC toolchain and the MSVC C++ build tools. Run the commands below from the repository root. The first build may require internet access to download dependencies and ONNX Runtime.

ติดตั้ง Rust พร้อม Windows MSVC toolchain และ MSVC C++ build tools แล้วรันคำสั่งต่อไปนี้จากโฟลเดอร์โปรเจกต์ การ build ครั้งแรกอาจต้องใช้อินเทอร์เน็ตเพื่อดาวน์โหลด dependencies และ ONNX Runtime

Build a debug executable / สร้างโปรแกรมสำหรับพัฒนา:

~~~powershell
cargo build --locked
~~~

Executable / ไฟล์โปรแกรม: `target/debug/ktranslator.exe`

Build an optimized release executable / สร้างโปรแกรม release:

~~~powershell
cargo build --release --locked
~~~

Executable / ไฟล์โปรแกรม: `target/release/ktranslator.exe`

Create a portable Windows package (builds release first) / สร้าง ZIP แบบ portable (build release ให้อัตโนมัติ):

~~~powershell
cargo dist
~~~

The default ZIP name uses the version in `Cargo.toml`: `dist/KTranslator-V<version>-win-x64.zip`. The examples below are alternatives; choose an unused `--version` for each package. Missing locked dependencies are fetched if needed.

ชื่อ ZIP เริ่มต้นใช้เวอร์ชันจาก `Cargo.toml`: `dist/KTranslator-V<version>-win-x64.zip` ตัวอย่างต่อไปนี้เป็นทางเลือก ให้เลือก `--version` ที่ยังไม่มีไฟล์ ZIP ชื่อเดียวกัน ระบบจะดาวน์โหลด dependencies ที่ขาดเมื่อจำเป็น

`--version` changes the ZIP filename only; it does not change the version embedded in the executable.

`--version` เปลี่ยนเฉพาะชื่อไฟล์ ZIP ไม่ได้เปลี่ยนเวอร์ชันใน executable ที่ build ไว้

~~~powershell
cargo dist --version "0.1.0-test"
~~~

To package an existing release build without rebuilding, use `--skip-build`. Rebuild first if the code has changed; otherwise the ZIP contains the old executable:

ถ้า build release ไว้แล้วและต้องการแพ็กอย่างเดียว ใช้ `--skip-build` หากแก้โค้ดหลัง build ต้อง build ใหม่ก่อน ไม่เช่นนั้น ZIP จะมีโปรแกรมเวอร์ชันเก่า:

~~~powershell
cargo dist --skip-build --version "0.1.0-test"
~~~

`--source-directory` and `--output-directory` can override the defaults `target/release` and `dist` / สามารถใช้ `--source-directory` และ `--output-directory` เพื่อเปลี่ยนโฟลเดอร์ต้นทางและปลายทางได้:

~~~powershell
cargo dist --skip-build --source-directory "target/release" --output-directory "dist-test" --version "0.1.0-test"
~~~

The ZIP in `dist/` contains the executable, runtime DLLs, fonts, dependency inventory and checksums. Models, personal settings, translation history, logs and API keys are excluded. It may require the Microsoft Visual C++ Redistributable and compatible GPU drivers on the target PC. The script refuses to replace an existing ZIP.

ไฟล์ ZIP ใน `dist/` ประกอบด้วยโปรแกรม DLL ฟอนต์ รายการ dependencies และ checksum โดยไม่รวมโมเดล การตั้งค่า ประวัติ log หรือ API key เครื่องปลายทางอาจต้องติดตั้ง Microsoft Visual C++ Redistributable และไดรเวอร์ GPU ที่รองรับ สคริปต์จะไม่เขียนทับ ZIP ที่มีอยู่

When settings cannot be read, the application preserves the damaged file and attempts to restore the previous backup, notifying the user. A preserved legacy file may contain sensitive information; keep it private. See the [release review checklist](docs/release-readiness.md) before distribution.

หากไฟล์ตั้งค่าเสีย โปรแกรมจะเก็บไฟล์เดิมไว้และพยายามกู้คืนจากสำรอง พร้อมแจ้งผู้ใช้ ไฟล์เก่าที่เก็บไว้อาจมีข้อมูลสำคัญจึงควรเก็บเป็นส่วนตัว โปรดตรวจ [รายการเตรียม release](docs/release-readiness.md) ก่อนแจกจ่าย

Run the regular tests / รันชุดทดสอบทั่วไป:

~~~powershell
cargo test --locked
cargo test --locked -p xtask
~~~

Additional ignored tests have individual requirements such as local models, an interactive Windows desktop, DirectML, or network access.

การทดสอบที่กำหนดเป็น ignored มีข้อกำหนดแตกต่างกัน เช่น โมเดลในเครื่อง หน้าจอ Windows ที่ใช้งานอยู่ DirectML หรือเครือข่าย

## Screenshots / ภาพตัวอย่าง

<p align="center">
  <img src="https://github.com/user-attachments/assets/b1bda0e3-b0b1-4f01-9186-cfdd70bc3d77" alt="KTranslator light theme" width="49%">
  <img src="https://github.com/user-attachments/assets/486257e8-3505-4904-86f1-b9c2f1734c5c" alt="KTranslator dark theme" width="49%">
  <img src="https://github.com/user-attachments/assets/44f4f680-e7d7-47df-8ee4-d2e746130e4b" alt="KTranslator image processing" width="49%"/>
  <img src="https://github.com/user-attachments/assets/28210e7a-372a-4a5a-83d3-92e572d0deec" alt="KTrabslator display" width="49%"/>
  <img width="2727" height="1421" alt="{B020A3CA-6579-416E-97D7-D8769A49518B}" src="https://github.com/user-attachments/assets/dcd4bd84-b6a3-40f6-82b7-a83be42c0c3b" />

</p>

## Acknowledgements / โครงการที่เกี่ยวข้อง

KTranslator uses [egui](https://github.com/emilk/egui), [ONNX Runtime](https://onnxruntime.ai/), [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR), [oar-ocr](https://github.com/GreatV/oar-ocr), [Manga-OCR](https://github.com/kha-white/manga-ocr), and [Hayai Inpaint Nano](https://huggingface.co/JustANormalTinkerer/hayai-inpaint-nano), among other open-source projects.

<a id="license"></a>
## License / สัญญาอนุญาต

Copyright © 2026 Supawit Kaennak. Licensed under the [GNU General Public License v3.0](LICENSE).

Third-party libraries, fonts, datasets, native binaries and downloaded models have their own terms. See [third-party licenses and provenance](docs/third-party-licenses.md) for attribution and items still requiring verification; the Windows ZIP also contains the collected notices.

ไลบรารี ฟอนต์ ชุดข้อมูล DLL และโมเดลจากผู้พัฒนาอื่นมีเงื่อนไขของตนเอง ดูแหล่งที่มาและรายการที่ยังต้องตรวจสอบได้ใน [ข้อมูล license ของส่วนประกอบอื่น](docs/third-party-licenses.md) โดย ZIP สำหรับ Windows มีไฟล์ประกาศสิทธิ์ที่รวบรวมไว้ด้วย
