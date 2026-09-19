# Product Requirements Document (PRD) & Technical Architecture
## Project Core: Portable Native Accessible Student Workstation (PNASW)

---

## 1. Product Overview & Vision

### 1.1 Objective
The Portable Native Accessible Student Workstation (PNASW) is a single-binary, zero-dependency, ultra-stable desktop word processor built in pure Rust. It is engineered explicitly for students with visual, auditory, motor, and cognitive disabilities. 

The application provides an enterprise-grade academic workstation combining layout-accurate document ingestion (including EPUB3, DAISY, and NISO formats), multi-engine local and cloud Text-to-Speech (TTS) with real-time Digital Signal Processing (DSP) audio effects, concurrent hardware scanning/OCR, accessible STEM manipulation, and hybrid local/cloud AI orchestration.

### 1.2 Core Pillars
*   **Absolute Accessibility First:** Native integration with the Windows UI Automation (UIA) pipeline. The application canvas exposes style, heading, and boundary adjustments directly to OS screen readers in real time.
*   **100% Portability (Zero-Install):** Operates entirely out of a single folder (e.g., on a thumb drive). All application state, keys, and voice profiles are managed via a localized, portable SQLite3 database file rather than the Windows Registry.
*   **Bulletproof Memory Isolation:** Bypasses legacy single-threaded contiguous UI models to ensure the system never crashes, lags, or freezes during heavy machine learning executions or when parsing 1,000+ page scanning queues.
*   **Academic Page Fidelity:** Preserves strict spatial layout structure, physical page boundaries, headers, footers, and footnotes to ensure accurate, exam-compliant academic citations and page referencing.

---

## 2. Directory Architecture & Environment Setup

```text
portable-editor-root/
│
├── .cargo/
│   └── config.toml               # Forces MSVC static C-runtime (+crt-static)
├── Cargo.toml                    # Core Workspace Configuration Manifest
│
├── app/
│   └── src/                      # Winit main application, events, and UI glue
│
├── core_engine/
│   └── src/                      # Ropey core, AST parser, EPUB/DAISY/NISO book engines
│
├── audio_pipeline/
│   └── src/                      # CPAL scheduler, FunDSP audio graph, engine matrix
│
├── ocr_pipeline/
│   └── src/                      # ORT (ONNX Runtime) PaddleOCR, WinOCR COM hooks
│
└── target_bin/                   # Production-ready execution folder
    ├── editor.exe
    ├── app_state.db              # Portable SQLite3 database (Settings, Keys, Speech Elements)
    ├── runtimes/                 # Extracted FFI native components
    │   ├── coqui_xtts.dll
    │   └── tesseract.dll
    ├── models/                   # Quantized ONNX parameters
    │   ├── paddle_det.onnx
    │   ├── paddle_rec.onnx
    │   ├── piper_en.onnx
    │   └── kokoro.onnx
    └── fonts/
        └── OpenDyslexic-Regular.ttf
```

---

## 3. SQLite3 Schema Specification (`app_state.db`)

To ensure portability and immediate access across all worker threads, a single SQLite3 local instance manages all system records. Tables use strict constraints to isolate user preferences:

```sql
-- 1. Encrypted API Keys and Engine Enclaves
CREATE TABLE IF NOT EXISTS cloud_ai_providers (
    provider_id TEXT PRIMARY KEY,       -- 'openai', 'anthropic', 'openrouter'
    api_key_encrypted BLOB NOT NULL,    -- DPAPI encrypted byte arrays
    endpoint_override TEXT,
    is_active INTEGER DEFAULT 0
);

-- 2. Audio Profiles (Core Speech Elements)
CREATE TABLE IF NOT EXISTS speech_elements (
    element_id TEXT PRIMARY KEY,        -- 'heading_1', 'body_text', 'footnote_style'
    engine_type TEXT NOT NULL,         -- 'Piper', 'Kokoro', 'Coqui', 'Sapi', 'CloudTTS'
    voice_id TEXT NOT NULL,
    rate REAL DEFAULT 1.0,
    pitch REAL DEFAULT 1.0,
    volume REAL DEFAULT 1.0,
    enable_reverb INTEGER DEFAULT 0,
    reverb_room_size REAL DEFAULT 0.5,
    enable_compression INTEGER DEFAULT 0,
    compression_threshold_db REAL DEFAULT -12.0,
    enable_echo INTEGER DEFAULT 0,
    echo_delay_ms REAL DEFAULT 150.0
);

-- 3. Typographic Visual Custom Styles
CREATE TABLE IF NOT EXISTS visual_styles (
    style_name TEXT PRIMARY KEY,       -- Maps 1:1 with speech_elements.element_id
    font_family TEXT NOT NULL,
    font_size REAL NOT NULL,
    line_spacing REAL DEFAULT 1.5,
    text_color_hex TEXT DEFAULT '#000000',
    bg_highlight_hex TEXT DEFAULT NULL
);

-- 4. Application Configuration Variables
CREATE TABLE IF NOT EXISTS global_settings (
    setting_key TEXT PRIMARY KEY,
    setting_value TEXT NOT NULL
);
```

---

## 4. Phased Implementation Engineering Specification

### Phase 1: Core Memory Architecture, Window Framework, & Selection Layout
*   **Objective:** Construct a highly stable layout rendering engine and basic window canvas capable of processing text in multi-threaded environments.
*   **Technical Dependencies:** `winit`, `wgpu`, `ropey`, `cosmic-text`, `rusqlite`.
*   **Requirements:**
    *   Initialize a low-level native window with a graphics render loop.
    *   Wrap a thread-safe `Rope` structure (`Arc<RwLock<Rope>>`) inside the application loop.
    *   Map character data out of the Rope structure directly into the view buffer rows of `cosmic-text`.
    *   Initialize `rusqlite` out of `app_state.db` at application boot using static data mappings.
    *   Maintain absolute control over the input selection pointer. The application must track the exact screen coordinate indices (`line`, `character_index`) for both the anchor and the current cursor location.
*   **Verification Constraint:** Opening a raw text mock file containing over 500,000 characters must execute instantaneously with a static memory footprint and zero interface lag.

### Phase 2: Native Accessibility Infrastructure & Screen Reader Style Announcements
*   **Objective:** Expose the custom graphics window to the Windows OS accessibility framework and announce style changes natively.
*   **Technical Dependencies:** `accesskit`, `accesskit_winit`.
*   **Requirements:**
    *   Instantiate an AccessKit accessibility adapter inside the runtime thread.
    *   Convert paragraph allocations inside the document core into distinct AccessKit `Node` trees using standard `Role::Paragraph` structures.
    *   **Native Style Announcements:** Map layout attributes (e.g., Font modifications, Heading level transitions, Highlight shifts) as inline text attributes inside the AccessKit node (`accesskit::TextAttribute`). This allows screen readers to announce text styling modifications natively if the user has enabled style announcements in their screen reader settings (e.g., NVDA or JAWS).
    *   Provide strict selection updates to the accessibility layers. When the editing cursor changes location on the screen, update the `TextSelection` indices within AccessKit immediately.
*   **Verification Constraint:** Moving the caret into a text block designated as a custom style heading must trigger a native style notification event inside NVDA without breaking line tracking.

### Phase 3: Hardware Capture Pipeline & Multi-Engine OCR Harness
*   **Objective:** Interface with hardware capturing devices and run text extraction tasks entirely in the background.
*   **Technical Dependencies:** `tokio`, `ort` (ONNX Runtime), `windows` (Media::Ocr framework).
*   **Requirements:**
    *   Configure a multi-threaded processing scheduler via Tokio to handle incoming document payloads.
    *   Implement **Foreground Scanning Modes** and **Background Scanning Modes** (asynchronously extracts text while the user types).
    *   Build the OCR orchestration layers: Windows OCR Handle and PaddleOCR ONNX Handle.
    *   Stream processed text tokens back to the main thread via cross-thread channels (`tokio::sync::mpsc`). Inject the text into the `Rope` engine without disrupting the user's cursor focus.
*   **Verification Constraint:** Continuously feeding 50MB scanner bitmaps into the background capture pipeline must not drop the main UI frame rate below 60 FPS.

### Phase 4: Audio Synthesis System & DSP Effects Pipeline
*   **Objective:** Interface with multiple speech engines and construct a digital audio effects processor.
*   **Technical Dependencies:** `cpal`, `fundsp`, `libloading` (for Coqui dynamic calls), native SAPI bindings.
*   **Requirements:**
    *   Configure a multi-channel hardware output thread loop via `cpal`.
    *   Integrate speech synthesis endpoints: SAPI, Piper (ONNX via `ort`), Kokoro (ONNX via `ort`), and a dynamic wrapper layer for a custom compiled Coqui C++ DLL.
    *   Build a mathematical audio processing graph via `fundsp` containing controllable modules for **Reverb**, **Compression**, **Echo / Delay**, and **Equalization**.
    *   Provide tracking data from the synthesis engines. As a word is synthesized, the engine must return token markers (`CharacterStart`, `CharacterEnd`) to the UI thread. The UI updates the visible canvas highlight and shifts the AccessKit selection vector simultaneously.
    *   Implement an offline file exporter. This passes synthesized float buffers directly into an file writer (like the `hound` crate) to compile standalone audio files at maximum processing speed without audio playback.
*   **Verification Constraint:** Switching between different speech engine nodes mid-sentence must maintain constant audio output levels without generating audible audio popping or cracking artifacts.

### Phase 5: Accessible Book Format Parsers, Style Engine, & STEM Compilers
*   **Objective:** Provide parsing and structural formatting for industry-standard accessible books.
*   **Technical Dependencies:** `docx-rs`, `lopdf`, `quick-xml`, `zip`, `typst-ide` / lightweight mathematical text tokenizers.
*   **Requirements:**
    *   **EPUB3 Spec Parser:** Read container configurations, follow the Navigation Document (`nav.xhtml`), extract semantic content nodes, and split documents accurately based on spine element layouts.
    *   **DAISY 2.02 Parser:** Parse the multi-part file matrix (`.ncc`, `.smil`, `.html`). Ensure synchronized cross-linking between text segments and audio timeline fragments.
    *   **NISO Z39.86 Parser:** Unpack structural XML configurations (`.xml` or `.dtbook`). Map advanced layout properties (sidebars, production notes, page numbers) cleanly onto the core layout engine canvas.
    *   Build a visual style modification manager that updates `visual_styles` and `speech_elements` inside `app_state.db` asynchronously.
    *   Build a STEM equation editing system. This renders inline LaTeX notation visually using vector rendering tracks, while passing structured semantic MathML data blocks straight into AccessKit for clear screen reader speech translation.
*   **Verification Constraint:** Ingesting an encrypted or nested structural NISO Z39.86 digital textbook must cleanly populate the navigation sidebar and text canvas instantly without memory leaks.

### Phase 6: Hybrid Multi-Model AI Orchestrator (Local & Cloud Enclaves)
*   **Objective:** Provide deep layout correction and content processing tools without compromising user privacy or offline application stability.
*   **Technical Dependencies:** `ort` (quantized local model support), `reqwest` (Cloud API calls), `dpapi` (Windows Data Protection API bindings).
*   **Requirements:**
    *   **Secure API Management:** Read keys out of `cloud_ai_providers`. Use the Windows **DPAPI** protocol via Rust FFI to encrypt API keys before storing them in the SQLite file, ensuring they are only decrypted in memory when making active cloud API calls.
    *   Implement secure `reqwest` HTTP streaming endpoints to orchestrate cloud API tasks (e.g., OpenAI, Anthropic, OpenRouter) over isolated worker threads.
    *   Provide an **Image Alternative Text Module**. This extracts scanned drawings or geometrical diagrams from the document layer, processes them through local vision networks, and injects clear descriptive text strings directly into the file's alternate text properties.
    *   Provide a **Structural Reconstruction Engine**. This cleans up fragmented text layouts resulting from multi-column scanning processing errors, restoring logical text hierarchies without changing the primary character logs.
*   **Verification Constraint:** Making concurrent requests to a Cloud LLM via background workers must run entirely isolated from the editor interface, keeping the UI fully interactive and responsive.

---

## 5. AI-Driven Programming Prompts

### Phase 1 AI Prompt: Portable SQLite3 Database & Core Memory Initialization
```text
Context: You are writing the core data and database infrastructure for a highly stable, portable Rust word processor.
Task: Create a standalone, decoupled module named `core_engine` that handles thread-safe data synchronization using a local SQLite3 configuration database (`app_state.db`).

Requirements:
1. Initialize a portable connection to a local SQLite3 file named `app_state.db` using the `rusqlite` crate. Create tables named `cloud_ai_providers`, `speech_elements`, `visual_styles`, and `global_settings` based on the system PRD if they do not exist.
2. Provide a thread-safe configuration management module that reads data from the `visual_styles` and `speech_elements` tables at application boot and exposes them as read-only configurations across runtime operations.
3. Wrap a thread-safe `Rope` structure (`Arc<RwLock<ropey::Rope>>`) alongside a custom tracking system named `DocumentAst`.
4. Integrate this module with `cosmic-text`. Write a functional mapping system that takes the current text rows out of the `Rope` block, reads the styling arrays inside the `DocumentAst`, and constructs active layout rows inside a `cosmic_text::Buffer`.
5. Provide a thread-safe tracking structure for the editing selection pointer (`CursorTracker`) that maintains exact metadata for both the text anchor index and the active insertion caret index.

Output: Provide only clean, fully documented, decoupled Rust source code for this engine module. Do not generate code for window frame setups or drawing loops.
```

### Phase 2 AI Prompt: AccessKit Adaptive Mappings & Native Style Announcements
```text
Context: You are building the native platform accessibility engine for a custom graphics word processor canvas in Rust.
Task: Create an isolated module named `accessibility_bridge` that links the `core_engine` data layers directly into the `accesskit` and `accesskit_winit` ecosystems.

Requirements:
1. Implement a processing function named `rebuild_accessibility_tree` that traverses the paragraphs within the core `Rope` engine and translates them into an active array of `accesskit::Node` structures using `Role::Paragraph`.
2. Map text styling modifications explicitly into AccessKit nodes. Each paragraph node must map its typographical styling attributes (e.g., Font Style transitions, Heading level changes, Background color configurations) into an explicit `accesskit::TextAttribute` vector. This allows screen readers to announce style changes natively if enabled in their settings.
3. Implement a reactive cursor tracking engine. When the main UI loop detects a change in the application selection pointer (from the `CursorTracker`), instantly calculate the correct line offset index and dispatch an accurate `accesskit::TextSelection` update to the window adapter.
4. Ensure the system handles text updates incrementally. The bridge should only update modified accessibility nodes, preventing performance drops when working with large documents.

Output: Provide only the clean, separate Rust source files for this accessibility adapter harness. Do not modify or rewrite the underlying data core files.
```

### Phase 5 AI Prompt: Accessible Book Layout Engine (EPUB3, DAISY 2.02, NISO Z39.86)
```text
Context: You are writing the advanced digital book parser subsystem for a portable accessible Rust word processor.
Task: Create an isolated, modular parser system named `accessible_book_engine` that ingests digital book formats and converts them into structured document text blocks.

Requirements:
1. Implement an **EPUB3 Parser Component** using `zip` and `quick-xml`. It must read container layouts, parse the Navigation XML Document, extract semantic text content nodes, and split documents cleanly based on spine element layouts.
2. Implement a **DAISY 2.02 Parser Component**. It must unpack the core document tracking files (`.ncc`, `.smil`, `.html`) and build an internal lookup table that links text blocks to explicit audio timeline markers.
3. Implement a **NISO Z39.86 Parser Component** that safely unpacks XML digital textbooks (`.xml` or `.dtbook`). It must map specialized layout blocks (headers, footers, sidebars, production notes, physical page numbers) cleanly into the core document structure.
4. Convert all parsed layout attributes into corresponding structural nodes within the `DocumentAst`, ensuring page breaks are explicitly mapped on the canvas view to preserve accurate academic references.
5. Ensure all parsing routines run safely inside isolated error-handling wrappers to prevent malformed XML files from causing application crashes.

Output: Provide only the clean, separate Rust source files for this book parsing subsystem. Do not modify the rendering pipeline or UI event loops.
```

### Phase 6 AI Prompt: Hybrid Secure AI Orchestrator (DPAPI Cloud Enclave)
```text
Context: You are building the hybrid local and cloud AI orchestration framework for an accessible academic word processor.
Task: Create an isolated module named `ai_orchestrator` that coordinates background text correction and image description tasks.

Requirements:
1. Implement an asynchronous worker thread pool that handles intensive layout and content processing operations entirely in the background.
2. Build a secure database adapter that interfaces with the `cloud_ai_providers` table. All API keys must be encrypted using the Windows **DPAPI** protocol via Rust FFI (invoking `CryptProtectData` and `CryptUnprotectData`) before being written to or read from the SQLite database file.
3. Build cloud integration clients using `reqwest` to manage data streams from secure remote endpoints (e.g., OpenAI, Anthropic, OpenRouter) asynchronously.
4. Build an **Image Alternative Text Module** using the `ort` runtime to execute quantized local vision networks. This handles extracted image buffers from scanned documents and populates their alternate text property nodes automatically.
5. All background tasks must communicate with the main application UI thread exclusively through non-blocking channels, keeping the editor canvas and speech synthesis pipelines fully responsive.

Output: Provide only the clean, isolated Rust code for this AI integration engine. Do not include user interface code.
```

---

## 6. Safe Integration Strategy (Avoiding Regression Checklist)

To ensure that newly generated AI blocks integrate smoothly without breaking existing features, follow these verification steps before compiling:

*   [ ] **Strict Type Isolation:** Ensure each phase module exposes its API boundaries via explicit, strongly typed input and output properties. Never pass raw, untyped data blocks between modules.
*   [ ] **Winit Custom Event Routing:** All background task updates must use `winit`'s thread-safe `EventLoopProxy` to signal the main interface thread. Do not attempt to update layout variables or accessibility nodes directly from background worker loops.
*   [ ] **Thread-Safe Data Handling:** Keep the core document text wrapped securely inside an `Arc<RwLock<Rope>>`. Background threads should request read access only when necessary, and write allocations should happen in quick, non-blocking steps to keep the interface fast and responsive.
*   [ ] **Comprehensive Error Handling:** Wrap all external system interfaces (such as scanner drivers, audio hardware pipelines, and machine learning models) in robust, clean error handling types. A failure in an individual component must be caught safely and reported to the user interface via an accessible notification without crashing the main application executable.