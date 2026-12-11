# KTranslator
[ภาษาไทย (Thai)](#thai) | [English](#english)

<p align="center">
  <img width="1870" height="700" alt="Untitled-1" src="https://github.com/user-attachments/assets/1c98df65-9ddb-4c00-9d6d-74b20c826134" />
</p>

---

### Light and dark mode.<br>

<img width="49.5%" alt="{50DD82E5-88C4-4AE2-A873-C01D32746ED7}" src="https://github.com/user-attachments/assets/b1bda0e3-b0b1-4f01-9186-cfdd70bc3d77" />
<img width="49.5%" alt="{40518114-CC17-4295-B4BC-0EDA9472AE67}" src="https://github.com/user-attachments/assets/486257e8-3505-4904-86f1-b9c2f1734c5c" />

---

### Full Custom.

<img width="49.5%" alt="{04C0F398-557C-4EA1-9B76-6C58B7C5D91F}" src="https://github.com/user-attachments/assets/6f67d345-32ab-42c2-9c1b-25afd24b7173" />
<img width="49.5%" alt="{AEA44F49-F7B2-4065-9D8E-32E28D7597BE}" src="https://github.com/user-attachments/assets/acccc704-069c-4f1c-9b13-cf0463883c67" />
<img width="49.5%" alt="{5F6F21DA-B8AC-4AEB-BB24-B9D29430664E}" src="https://github.com/user-attachments/assets/5cd73a27-950f-4dcd-a0a7-6f7989807cf7" />
<img width="49.5%" alt="{901F3599-786F-4BBB-B0E0-B69C0B0652DC}" src="https://github.com/user-attachments/assets/f9628e45-f031-449b-ac97-5fdc7337e9b0" />
<img width="49.5%" alt="{8AA0AA33-E4F3-4D7B-8951-5BBFAB3E0842}" src="https://github.com/user-attachments/assets/3e8a6eea-833c-479b-b9ae-ee0ba65628d4" />
<img width="49.5%" alt="{C014C7AC-EA9F-4E16-BE99-91A376E420EF}" src="https://github.com/user-attachments/assets/f0411586-0846-4839-857d-c8ada109edd6" />
<img width="49.5%" alt="{8D71A7AB-DFC4-4474-AE78-8EEB3AE8DDA0}" src="https://github.com/user-attachments/assets/49d0bf91-049a-4d27-b9ff-9af47d95df4b" />
<img width="49.5%" alt="{1F3F1B98-EBEE-4FA2-A5AD-63D75CD76515}" src="https://github.com/user-attachments/assets/49cb6571-17da-4e34-b25b-93996deb3a4a" />
<img width="49.5%" alt="{D500958C-B98B-4583-B1DE-3017A5F92F18}" src="https://github.com/user-attachments/assets/8963eea6-70cf-4a78-813a-c98ed4a6200a" />
<img width="49.5%" alt="{66638E49-92EA-4CA6-A96E-F3D23FC67965}" src="https://github.com/user-attachments/assets/d5bc8f31-5574-4a9d-80da-eaba94540c18" />

---

### Result.

<img width="1434" height="1133" alt="{4A8257A1-E0E3-47E2-8E8B-85D1CDD238F9}" src="https://github.com/user-attachments/assets/d7e3a3aa-20ed-4ece-8f37-c57f1c94295a" />
<img width="1403" height="1091" alt="{85091599-8311-4E04-8F6E-8856210EAEC2}" src="https://github.com/user-attachments/assets/0dc92acd-550c-4fef-a4fc-02f7ca9e6f0f" />
<img width="1753" height="1027" alt="{F36B25EC-F345-4E78-90BF-19ED41236C54}" src="https://github.com/user-attachments/assets/090f86fe-37e2-4c67-9a74-f9b5b8d1c287" />


---

<a name="thai"></a>
## ภาษาไทย (Thai)

### Adaptive Inpaint (ทดลอง)

ใน Settings → Overlay เลือก **Adaptive Inpaint (LaMa)** และเลือกวิธีสร้าง mask หากเลือก **Comic Text Mask** ให้กด **Download text mask** (~55 MiB) เพื่อติดตั้ง [comic-text-mask ONNX](https://huggingface.co/DeWoke/comic-text-mask-onnx) (MIT) สำหรับแยกพิกเซลตัวอักษร จากนั้นเลือกโมเดลซ่อมภาพจาก dropdown และกด **Download model**:

- **Big LaMa (general)**: [LaMa-ONNX](https://huggingface.co/sapienkit/LaMa-ONNX) สำหรับภาพทั่วไป ประมาณ 198 MiB เก็บที่ `models/lama/lama_fp32.onnx`
- **LaMa Manga (illustrations)**: [LaMa Manga ONNX](https://huggingface.co/mayocream/lama-manga-onnx) ปรับแต่งสำหรับภาพมังงะและอนิเมะ ประมาณ 198 MiB เก็บที่ `models/lama/lama-manga.onnx`

ทั้งสองโมเดลมีใบอนุญาต Apache-2.0 ตามหน้า ONNX สามารถวางไฟล์ไว้ตามตำแหน่งข้างต้นแทนการดาวน์โหลดในแอปได้ ส่วน Text Mask เก็บที่ `models/inpaint-text-mask/model.onnx` โหมด Comic Text Mask ใช้วิธีซ่อมแบบเร็วกับพื้นหลังเรียบ และใช้ LaMa กับพื้นที่มีลวดลายเมื่อแยกข้อความได้ หากเลือก **Classic (without Comic Text Mask)** จะสร้าง mask จากสีและส่งให้ LaMa โดยไม่ใช้โมเดล Text Mask แต่วิธีนี้อาจลบเส้นภาพที่อยู่ใกล้ข้อความ หากสร้าง mask ไม่ได้จะใช้สีพื้นหลังสำรอง

คุณภาพขึ้นอยู่กับกรอบ OCR สีและลวดลายของภาพ โดยเฉพาะข้อความทับภาพที่มีรายละเอียดมากอาจลบไม่หมดหรือลบส่วนอื่นไปด้วย LaMa ใช้เวลาและหน่วยความจำเพิ่มเติมและไม่รับประกันความเร็วแบบวิดีโอเรียลไทม์ ระบบไม่สร้างฟอนต์เลียนแบบต้นฉบับ และบริเวณซ่อมที่ใหญ่กว่า 2048 พิกเซลด้านใดด้านหนึ่งจะกลับไปใช้สีพื้นหลังอัตโนมัติ

ระบบซ่อมแยกแต่ละบรรทัด OCR โดยใช้การซ่อมแบบเร็วเฉพาะเมื่อบริเวณรอบข้อความเกือบเป็นสีเดียว และทยอยส่งบริเวณที่มีลวดลายให้โมเดล หาก mask เริ่มต้นกว้างเกินไปจะลองปรับระดับความมั่นใจโดยยังต้องรักษาพิกเซลที่ตรวจพบส่วนใหญ่ไว้ บริเวณที่แยกข้อความไม่ได้หรือ mask ยังกว้างผิดปกติจะใช้สีพื้นหลังอัตโนมัติ โดยไม่ทำให้บริเวณอื่นยกเลิกไปด้วย หากคำแปลหนึ่งบล็อกประกอบด้วยหลายบรรทัด ผลที่ซ่อมสำเร็จจะแสดงทันที ส่วนบรรทัดที่ยังซ่อมไม่ได้จะใช้สีพื้นหลังสำรอง

หน้า Overlay แสดงสถานะ Inpaint ของแต่ละพื้นที่แบบอัตโนมัติ รวมจำนวนที่ LaMa ซ่อม บรรทัดที่ข้าม หรือพบข้อผิดพลาด และมีปุ่มลอง Inpaint อีกครั้ง หาก GPU ประมวลผลโมเดลไม่ได้ ระบบจะลอง CPU อัตโนมัติ หากเลือก WGC หรือ DXGI และเปิดโหมดอนุญาตให้จับภาพหน้าต่างโปรแกรม ภาพที่จับอาจติด overlay และเริ่มงานใหม่ซ้ำ สามารถปรับโหมดแคปจอได้ในหน้า General โดยการตั้งค่านี้มีผลต่อโปรแกรมอัดหน้าจออื่นด้วย

โปรแกรมแปลข้อความจากภาพหน้าจอบน Windows เขียนด้วย Rust ใช้ egui สำหรับหน้าจอติดต่อผู้ใช้ และใช้ Windows OCR หรือโมเดล ONNX ในการอ่านข้อความ ก่อนส่งข้อความไปยังผู้ให้บริการแปลที่เลือก

### ความสามารถของโปรแกรม
- **การเลือกพื้นที่เพื่อจับภาพหน้าจอ**: ผู้ใช้สามารถกำหนดขอบเขตพื้นที่หน้าจอเพื่อจับภาพข้อความ โดยสามารถย้ายตำแหน่ง ปรับขนาดกล่องเลือกได้แบบเรียลไทม์ และมีโหมดแสดงคำแปลทับตำแหน่งข้อความเดิม (Overlay Mode)
- **เอนจิน OCR**: เลือก Windows OCR, Built-in PaddleOCR หรือ MangaOCR แยกสำหรับโหมด Game, Manga/Comic และ Document ได้
  - **Windows OCR** ใช้ระบบรู้จำข้อความของ Windows และชุดภาษา OCR ที่ติดตั้งในเครื่อง
  - **Built-in PaddleOCR** ใช้โมเดลตรวจข้อความ PP-OCRv6 ร่วมกับโมเดลอ่านหลายภาษา PP-OCRv6 หรือโมเดลอ่านเฉพาะภาษา PP-OCRv5 ผ่าน ONNX Runtime
  - **MangaOCR** ใช้โมเดล ONNX สำหรับข้อความภาษาญี่ปุ่น รวมถึงข้อความแนวตั้ง
- **การตรวจจับข้อความและการจัดหน้า**: ใน Settings > OCR System > Advanced Text Detection เลือกได้ระหว่าง **None (Full Frame)** และ **YOLO Speech Bubble** หาก YOLO ไม่พบกรอบ โปรแกรมจะใช้ภาพเต็มพื้นที่ เปิด **Smart Text Grouping** ใน Text Cleaning เพื่อจัดกลุ่มบรรทัด OCR ก่อนแปล หรือปิดเพื่อแปลแยกตามบรรทัด เมื่อปิดจะปรับค่า Text Layout Analysis Heuristics ไม่ได้ แต่ค่าเดิมยังคงอยู่ Manga Mode มีค่าการเปิด–ปิดแยกจาก Game/Document; ใน Manga + YOLO โปรแกรมจัดกลุ่มตามกรอบที่พบ และใช้ค่าระยะเมื่อไม่พบกรอบ ผลการจัดกลุ่มขึ้นอยู่กับ OCR และการตรวจจับ
- **การตรวจจับภาษาต้นฉบับ**: เมื่อเลือก Auto Detect โปรแกรมพยายามระบุภาษาจากข้อความ OCR และข้อมูลจากเอนจิน สำหรับ Windows OCR จะพิจารณาชุดภาษา OCR ที่ติดตั้งอยู่ หากระบุภาษาไม่ได้จะส่งต่อให้บริการแปลตรวจจับเอง
- **การประมวลผลด้วย GPU**: ตั้งค่า CPU, DirectML, CUDA หรือ TensorRT ได้ใน Performance Tuning โดยต้องมีฮาร์ดแวร์และไลบรารีที่รองรับ
- **วิธีจับภาพ**: เลือก GDI, DXGI Desktop Duplication หรือ Windows Graphics Capture (WGC) ได้ใน Settings > General สำหรับการแปล ส่วนภาพนิ่งในหน้าต่างเลือกพื้นที่ใช้ GDI DXGI และ WGC ต้องอาศัย Windows และอุปกรณ์ที่รองรับ หากเริ่มไม่ได้โปรแกรมจะแสดงข้อผิดพลาดให้เลือกวิธีอื่น Windows อาจแสดงขอบหรือสัญลักษณ์ขณะ WGC ทำงาน เมื่อเปิด Allow Snip, DXGI/WGC อาจจับ overlay ของโปรแกรมไปแปลซ้ำได้ จึงควรปิด Allow Snip หากต้องการซ่อน overlay จากภาพที่จับ
- **Image Processing และประสิทธิภาพ**: ภาพตัวอย่างประมวลผลเบื้องหลังและอัปเดตเมื่อภาพหรือค่าปรับเปลี่ยน เริ่มที่ Upscale x1 หรือ x2 และใช้ x4 เมื่อข้อความเล็กมาก ภาพสำหรับ OCR และภาพหลังประมวลผลแต่ละภาพจำกัดที่ 32 ล้านพิกเซล หากเกินให้ลดขนาดพื้นที่หรือค่า Upscale
- **การประมวลผลข้อความ (Text Processing)**:
  - ระบบคัดกรองขยะ (Garbage Filtering): ลบตัวอักษรที่ซ้ำซ้อน บรรทัดว่าง หรือกลุ่มสัญลักษณ์พิเศษก่อนส่งคำแปล
  - การแปลงภาษาญี่ปุ่น: เลือกแปลงคานะครึ่งความกว้างเป็นเต็มความกว้างได้ ตัวเลือกลบฟูริกานะลบเฉพาะคานะในวงเล็บ ไม่ได้ตรวจตัวอ่านที่อยู่แยกจากข้อความหลัก
  - การแปลงจีนตัวย่อ/ตัวเต็มใช้ตารางอักขระภายใน อาจไม่ครอบคลุมทุกคำหรือความหมายตามบริบท
  - การตัดบรรทัดภาษาไทย: เพิ่มตำแหน่งแบ่งบรรทัดและพยายามรักษาสระและวรรณยุกต์ให้อยู่กับตัวอักษรที่เกี่ยวข้องใน Overlay
  - การแยกคำภาษาอังกฤษ: ใช้อัลกอริทึม wordninja ในการแยกตัวอักษรภาษาอังกฤษที่ติดกันออกเป็นคำ
- **ระบบแปลภาษา (Translation Providers)**:
  - Google Translate: ส่งคำขอไปยังบริการ Google Translate ผ่าน HTTP
  - Gemini API: เชื่อมต่อผ่านรหัส API Key จาก Google AI Studio
  - Groq API: เชื่อมต่อผ่าน API ไปยังโมเดลเช่น Llama หรือ Gemma
  - Claude (Anthropic): ประมวลผลภาษาด้วยโมเดลตระกูล Claude (เช่น Sonnet/Opus)
  - DeepSeek API: เข้าถึงโมเดลในราคาประหยัดจากค่าย DeepSeek
  - DeepL: ระบบ Neural Machine Translation สำหรับการแปลแบบรวดเร็วตรงไปตรงมา
  - Ollama / LM Studio: รองรับการรันโมเดลภาษา (Local LLM) ในเครื่องแบบออฟไลน์
  - Azure OpenAI: ระบบแปลภาษาสำหรับองค์กรผ่านเซิร์ฟเวอร์คลาวด์ของ Microsoft
  - OpenAI / Custom: ส่งคำขอไปยัง API ที่มีโครงสร้างแบบ OpenAI เช่น OpenRouter
- **การจัดการและการตั้งค่าโปรแกรม**:
  - การเปลี่ยนผู้ให้บริการ โมเดล หรือรูปแบบการแปลจะล้างผลเก่าและประมวลผลพื้นที่ใหม่ Google Translate และ DeepL ไม่รองรับ prompt รูปแบบ AI หรือการแก้ OCR ด้วย LLM
  - ขณะติดตั้งโมเดล โปรแกรมหยุด OCR ชั่วคราว และดาวน์โหลดไฟล์ชุดใหม่ก่อนแทนที่ไฟล์เดิม หากดาวน์โหลดไม่สำเร็จจะเก็บโมเดลเดิมไว้
  - แคชในหน่วยความจำระดับภาพ ข้อความ และบล็อก ช่วยนำผลการแปลที่ตรงกันกลับมาใช้ซ้ำ โดยสามารถตรวจสอบจำนวนและล้างแคชได้ใน Performance Tuning
  - ตั้งค่าสี ขนาดฟอนต์ ระยะขอบ และการจัดวาง Overlay ได้ รวมถึงเลือก Auto Inpaint เพื่อสุ่มสีพื้นหลังจากภาพรอบข้อความ
  - ตัวเลือกทดลอง **Follow source text angle** ใน Display Settings จัดคำแปลตามข้อความเอียงที่ Built-in PaddleOCR หรือ Windows OCR ตรวจพบ แนะนำใช้ Full Frame และปิด Deskew; Windows OCR ใช้มุมเดียวต่อภาพ ส่วน MangaOCR ยังไม่มีข้อมูลมุม การบิด perspective เป็นการประมาณตามกรอบ OCR และอาจกลับไปใช้การวางแบบปกติเมื่อข้อมูลไม่ชัดเจนหรือข้อความยาวเกินพื้นที่
  - **ปรับขนาดตัวอักษรอัตโนมัติ** ใช้ขนาด OCR และพื้นที่ที่มีเป็นเกณฑ์ โดยแถบขนาดตัวอักษรกำหนดค่าสูงสุด หากคำแปลยาวเกินพื้นที่อาจแสดง `…` และสามารถดูคำแปลเต็มใน Popup

### การติดตั้งและการเตรียมความพร้อม
1. **เลือก OCR และติดตั้งโมเดล**:
   - ไปที่ Settings > OCR System เลือกโหมด Game, Manga/Comic หรือ Document แล้วเลือกเอนจิน OCR สำหรับโหมดนั้น
   - Windows OCR ใช้ชุดภาษา OCR ที่ติดตั้งใน Windows ส่วน MangaOCR และ Built-in PaddleOCR ต้องดาวน์โหลดโมเดลจากปุ่มในหน้าตั้งค่า โดย PaddleOCR ต้องเลือกชุดภาษาที่ต้องการก่อน
   - โมเดล PaddleOCR แบบหลายภาษา PP-OCRv6 Small รองรับจีน ญี่ปุ่น อังกฤษ และ 46 ภาษาในกลุ่มอักษรละติน ส่วนภาษาไทย เกาหลี และอักษรซิริลลิกต้องเลือกโมเดลเฉพาะภาษา PP-OCRv5
   - หากใช้ YOLO Speech Bubble ให้เลือกใน Advanced Text Detection แล้วกด Download เมื่อยังไม่มีโมเดล
   - โปรแกรมดาวน์โหลดไฟล์โมเดลโดยตรงไปยัง `models/` ข้างไฟล์โปรแกรม เช่น `models/manga-ocr/`, `models/ppocr/<ชุดโมเดล>/` และ `models/bubble-yolo/` โดยไม่ต้องแตก ZIP เอง
2. **การรันด้วย GPU**:
   - หากต้องการรันผ่านการ์ดจอ NVIDIA ให้ติดตั้งไดรเวอร์กราฟิกล่าสุด และ [CUDA Toolkit](https://developer.nvidia.com/cuda-downloads) 
   - หากเลือกใช้ TensorRT จำเป็นต้องตั้งค่าความเข้ากันได้ของระบบในส่วน ONNX เพิ่มเติม
   - เลือก CPU หรือ DirectML ได้ใน Performance Tuning หากไม่ใช้ CUDA หรือ TensorRT
3. **การรับคีย์เชื่อมต่อบริการแปลภาษา (API Setup)**:
   - เลือกผู้ให้บริการและใส่คีย์ API ในหน้า Settings > AI Provider & API:
     - Google Translate: ใช้งานได้ทันทีโดยไม่ต้องใส่คีย์
     - Gemini: ขอคีย์ที่ [Google AI Studio](https://aistudio.google.com/)
     - Groq: ขอคีย์ที่ [Groq Console](https://console.groq.com/)
     - Claude: ขอคีย์ที่ [Anthropic Console](https://console.anthropic.com/)
     - DeepSeek: ขอคีย์ที่ [DeepSeek Platform](https://platform.deepseek.com/)
     - DeepL: ขอคีย์ที่ [DeepL Pro API](https://www.deepl.com/pro-api)
     - Ollama / LM Studio: ดาวน์โหลดโปรแกรมมารันในเครื่อง และชี้ URL ตามที่ระบบกำหนด
     - Azure OpenAI: ตั้งค่า Deployment Name และเชื่อมต่อคีย์ตามนโยบายองค์กร
     - OpenAI / Custom: ขอคีย์จาก [OpenAI Platform](https://platform.openai.com/) หรือ [OpenRouter](https://openrouter.ai/)

### การเริ่มต้นใช้งาน
1. เปิดโปรแกรมและตั้งค่าผู้ให้บริการแปลใน Settings > AI Provider & API
2. ใน Settings > OCR System เลือกโหมดและเอนจิน OCR ที่ต้องการ แล้วดาวน์โหลดโมเดลหากจำเป็น สำหรับหน้ามังงะให้เลือก Manga/Comic Mode
3. เลือกหน้าจอและพื้นที่ที่ต้องการแปลใน Region ตั้งค่าภาษาต้นฉบับและภาษาปลายทาง แล้วเริ่มแปล
4. เปิด Overlay Mode เพื่อแสดงคำแปลทับภาพ หรือเปิด Popup เพื่อดูข้อความแยกจากภาพ ตั้งค่าฟอนต์และสีได้ที่ Settings > Display Settings
5. Popup จะแสดงข้อความ OCR ก่อนระหว่างรอคำแปล หากต้องการเริ่ม OCR ทันทีที่จับภาพเปลี่ยน ให้ตั้ง Trigger Delay ใน Performance Tuning เป็น 0 ms และปรับ Capture Rate ของ Region ตามต้องการ ค่านี้อาจทำให้ OCR และบริการแปลถูกเรียกบ่อยขึ้น

### สร้างโปรแกรมจากซอร์ส
ติดตั้ง Rust พร้อม Windows MSVC toolchain และเครื่องมือ C++ สำหรับ MSVC จากนั้นรันในโฟลเดอร์โปรเจกต์:

```powershell
cargo build --release
```

ไฟล์โปรแกรมอยู่ที่ `target/release/ktranslator.exe` หรือใช้ `cargo run --release` เพื่อสร้างและเปิดโปรแกรม การสร้างครั้งแรกอาจต้องเชื่อมต่ออินเทอร์เน็ตเพื่อดาวน์โหลด dependencies และ ONNX Runtime

### ทดสอบโปรแกรม

รันชุดทดสอบทั่วไปด้วย `cargo test` การทดสอบเพิ่มเติม 24 รายการถูกกำหนดเป็น ignored เพราะต้องใช้ GPU, Windows desktop, โมเดล OCR หรือเครือข่าย หากต้องการรันให้เตรียมดังนี้:

1. ติดตั้งโมเดล MangaOCR และ PaddleOCR ทุกชุดภาษาที่ต้องการทดสอบไว้ใต้ `target/release/models/manga-ocr` และ `target/release/models/ppocr` ตามลำดับ
2. เตรียมสำเนาโมเดล PaddleOCR และดาวน์โหลดโมเดล YOLO สำหรับทดสอบ:

```powershell
New-Item -ItemType Directory -Force target/ocr-model-check | Out-Null
if (-not (Test-Path target/ocr-model-check/models)) {
    Copy-Item -Recurse target/release/models/ppocr target/ocr-model-check/models
}
Invoke-WebRequest 'https://huggingface.co/Kiuyha/Manga-Bubble-YOLO/resolve/main/onnx/yolo26n.onnx' -OutFile target/yolo-validation.onnx
```

3. รัน `cargo test -- --ignored --test-threads=1` บน Windows desktop ที่เปิดใช้งานอยู่ พร้อม English Windows OCR และ DirectML ชุดนี้จะเปิดหน้าต่างทดสอบชั่วคราว ดาวน์โหลดโมเดลภาษาไทยลงโฟลเดอร์ทดสอบชั่วคราว และส่งข้อความตัวอย่างไป Google Translate ภาพ OCR สังเคราะห์อยู่ใน `tests/fixtures` แล้ว

---

<a name="english"></a>
## English

KTranslator V2 is a Windows screen translation application written in Rust. It uses egui for its interface and Windows OCR or ONNX models to recognize text before sending it to the selected translation provider.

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
1. Launch the application and configure a translation provider in Settings > AI Provider & API.
2. In Settings > OCR System, select a mode and OCR engine, then download its models if needed. Choose Manga/Comic Mode for manga pages.
3. In a Region, select the screen and capture area, set the source and target languages, and start translation.
4. Enable Overlay Mode to place the translation over the image, or open the popup to read it separately. Configure fonts and colors in Settings > Display Settings.
5. The popup displays recognized text while translation is pending. To start OCR immediately after a capture changes, set Trigger Delay to 0 ms in Performance Tuning and adjust the region's Capture Rate. This can increase OCR and translation requests.

### Build from source
Install Rust with the Windows MSVC toolchain and the MSVC C++ build tools, then run this from the project directory:

```powershell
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
โปรแกรม KTranslator V2 มีการเรียกใช้ชุดข้อมูล เครื่องมือ และโมเดลจากโครงการต่อไปนี้:
- **egui / eframe**: เฟรมเวิร์กสำหรับสร้างอินเตอร์เฟซผู้ใช้เขียนด้วยภาษา Rust พัฒนาโดย Emil Ernerfeldt
- **ONNX Runtime (ort crate)**: รันไทม์ข้ามแพลตฟอร์มสำหรับรันโมเดลปัญญาประดิษฐ์ พัฒนาโดย Microsoft
- **PaddleOCR**: ชุดโมเดลตรวจจับและจำแนกอักษร พัฒนาโดย PaddlePaddle (Baidu)
- **oar-ocr**: ไลบรารี Rust สำหรับรันกระบวนการ PaddleOCR ด้วย ONNX Runtime
- **Manga-OCR**: โมเดลสแกนตัวหนังสือภาษาญี่ปุ่น พัฒนาโดย **kha-white** (แปลงเป็นเวอร์ชัน ONNX โดย **l0wgear**) อ้างอิงชุดข้อมูลโครงสร้างจากโครงการ Manga109
- **wordninja**: โค้ดสำหรับแยกคำภาษาอังกฤษประมวลผลจากความถี่คำใน Wikipedia พัฒนาโดย Derek Anderson
- **screenshots**: ไลบรารีสำหรับตรวจสอบจอและจับภาพด้วย GDI
- **windows-capture**: ไลบรารีสำหรับ Windows Graphics Capture

### References and Acknowledgements
KTranslator V2 utilizes tools, models, and libraries from the following projects:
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
