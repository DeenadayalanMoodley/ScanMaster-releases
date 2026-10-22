// Keyboard manager — mirrors scan_master/keyboard_manager.py.
// Maps feature names ("file.save") to key chords ("Ctrl+S").
// Profiles stored in SQLite keyboard_profiles / keyboard_bindings tables.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Input;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Input;

// ── Feature definition ────────────────────────────────────────────────────────

public record FeatureDefinition(string Name, string DefaultChord, string Description, string Category);

// ── Feature registry ──────────────────────────────────────────────────────────

public static class FeatureRegistry
{
    public static readonly IReadOnlyList<FeatureDefinition> All = new[]
    {
        // File
        new FeatureDefinition("file.new",            "Ctrl+N",          "New document",           "File"),
        new FeatureDefinition("file.open",            "Ctrl+O",          "Open document",          "File"),
        new FeatureDefinition("file.save",            "Ctrl+S",          "Save",                   "File"),
        new FeatureDefinition("file.save_as",         "F12",    "Save As",                "File"),
        new FeatureDefinition("file.export_as",       "",                "Export As",              "File"),
        new FeatureDefinition("file.close_tab",       "Ctrl+W",          "Close tab",              "File"),
        new FeatureDefinition("file.print",           "Ctrl+P",          "Print",                  "File"),
        new FeatureDefinition("file.print_preview",   "",                "Print preview",          "File"),
        new FeatureDefinition("file.page_setup",      "",                "Page setup",             "File"),
        new FeatureDefinition("file.exit",            "Alt+F4",          "Exit",                   "File"),

        // Edit
        new FeatureDefinition("edit.undo",            "Ctrl+Z",          "Undo",                   "Edit"),
        new FeatureDefinition("edit.redo",            "Ctrl+Y",          "Redo",                   "Edit"),
        new FeatureDefinition("edit.cut",             "Ctrl+X",          "Cut",                    "Edit"),
        new FeatureDefinition("edit.copy",            "Ctrl+C",          "Copy",                   "Edit"),
        new FeatureDefinition("edit.paste",           "Ctrl+V",          "Paste",                  "Edit"),
        new FeatureDefinition("edit.paste_plain",     "Ctrl+Shift+V",    "Paste plain text",       "Edit"),
        new FeatureDefinition("edit.select_all",      "Ctrl+A",          "Select All",             "Edit"),
        new FeatureDefinition("edit.find",            "Ctrl+F",          "Find",                   "Edit"),
        new FeatureDefinition("edit.replace",         "Ctrl+H",          "Replace",                "Edit"),
        new FeatureDefinition("edit.goto_page",       "Ctrl+G",          "Go to page",             "Edit"),
        // Word Count lives under Tools; keep the feature name stable for any saved chords.
        new FeatureDefinition("tools.word_count",     "",                "Word count",             "Tools"),

        // View
        new FeatureDefinition("view.zoom_in",         "Ctrl+OemPlus",    "Zoom in",                "View"),
        new FeatureDefinition("view.zoom_out",        "Ctrl+OemMinus",   "Zoom out",               "View"),
        new FeatureDefinition("view.zoom_reset",      "Ctrl+D0",         "Reset zoom",             "View"),
        new FeatureDefinition("view.next_document",   "Ctrl+Tab",        "Next document tab",      "View"),
        new FeatureDefinition("view.prev_document",   "Ctrl+Shift+Tab",  "Previous document tab",  "View"),
        new FeatureDefinition("view.next_pane",       "F6",              "Next panel",             "View"),
        new FeatureDefinition("view.prev_pane",       "Shift+F6",        "Previous panel",         "View"),
        new FeatureDefinition("view.styles_pane",     "Ctrl+Alt+Shift+S","Toggle Styles pane",     "View"),
        new FeatureDefinition("view.read_status_bar", "",                "Read status bar",        "View"),

        // Insert
        new FeatureDefinition("insert.page_break",    "Ctrl+Return",     "Insert page break",      "Insert"),
        new FeatureDefinition("insert.image",         "",                "Insert image",           "Insert"),
        new FeatureDefinition("insert.table",         "",                "Insert table",           "Insert"),
        new FeatureDefinition("insert.datetime",      "",                "Insert date/time",       "Insert"),
        new FeatureDefinition("insert.bookmark",      "",                "Insert bookmark",        "Insert"),
        new FeatureDefinition("insert.next_bookmark", "",                "Next bookmark",          "Insert"),
        new FeatureDefinition("insert.prev_bookmark", "",                "Previous bookmark",      "Insert"),

        // Format
        new FeatureDefinition("format.bold",          "Ctrl+B",          "Bold",                   "Format"),
        new FeatureDefinition("format.italic",        "Ctrl+I",          "Italic",                 "Format"),
        new FeatureDefinition("format.underline",     "Ctrl+U",          "Underline",              "Format"),
        new FeatureDefinition("format.strikethrough", "Ctrl+Shift+K",    "Strikethrough",          "Format"),
        new FeatureDefinition("format.superscript",   "Ctrl+Shift+OemPlus", "Superscript",         "Format"),
        new FeatureDefinition("format.subscript",     "Ctrl+OemPlus",    "Subscript",              "Format"),
        new FeatureDefinition("format.heading1",      "Ctrl+Alt+D1",         "Heading 1",              "Format"),
        new FeatureDefinition("format.heading2",      "Ctrl+Alt+D2",         "Heading 2",              "Format"),
        new FeatureDefinition("format.heading3",      "Ctrl+Alt+D3",         "Heading 3",              "Format"),
        new FeatureDefinition("format.heading4",      "Ctrl+Alt+D4",         "Heading 4",              "Format"),
        new FeatureDefinition("format.heading5",      "Ctrl+Alt+D5",         "Heading 5",              "Format"),
        new FeatureDefinition("format.heading6",      "Ctrl+Alt+D6",         "Heading 6",              "Format"),
        new FeatureDefinition("format.normal",        "Ctrl+Alt+D0",         "Normal paragraph",       "Format"),
        new FeatureDefinition("format.font",          "",                "Font dialog",            "Format"),
        new FeatureDefinition("format.paragraph",     "",                "Paragraph dialog",       "Format"),
        new FeatureDefinition("format.styles",        "",                "Styles dialog",          "Format"),
        new FeatureDefinition("format.apply_style",   "Ctrl+Shift+S",    "Apply style (focus box)","Format"),
        new FeatureDefinition("format.bullets",       "",                "Bullets/numbering",      "Format"),

        // Pages
        new FeatureDefinition("pages.first",          "Alt+PageUp",       "First page",             "Pages"),
        new FeatureDefinition("pages.prev",           "Ctrl+PageUp",      "Previous page",          "Pages"),
        new FeatureDefinition("pages.next",           "Ctrl+PageDown",    "Next page",              "Pages"),
        new FeatureDefinition("pages.last",           "Alt+PageDown",        "Last page",              "Pages"),
        new FeatureDefinition("pages.insert_after",   "",                "Insert page after",      "Pages"),
        new FeatureDefinition("pages.insert_before",  "",                "Insert page before",     "Pages"),
        new FeatureDefinition("pages.delete",         "",                "Delete page",            "Pages"),
        new FeatureDefinition("pages.move_up",        "",                "Move page up",           "Pages"),
        new FeatureDefinition("pages.move_down",      "",                "Move page down",         "Pages"),

        // Speech
        new FeatureDefinition("speech.read_all",      "Ctrl+F2",         "Read all",               "Speech"),
        new FeatureDefinition("speech.read_selection","F2",              "Read from cursor",       "Speech"),
        new FeatureDefinition("speech.stop",          "F4",          "Stop speech",            "Speech"),
        new FeatureDefinition("speech.pause",         "F3",      "Pause/resume speech",    "Speech"),
        new FeatureDefinition("speech.read_char",     "",                "Read character",         "Speech"),
        new FeatureDefinition("speech.read_word",     "Ctrl+F6",         "Read word",              "Speech"),
        new FeatureDefinition("speech.read_line",     "Ctrl+F7",         "Read line",              "Speech"),
        new FeatureDefinition("speech.read_sentence", "",                "Read sentence",          "Speech"),
        new FeatureDefinition("speech.read_paragraph","",                "Read paragraph",         "Speech"),
        new FeatureDefinition("speech.read_page",     "",                "Read page",              "Speech"),
        new FeatureDefinition("speech.prev_word",     "",                "Previous word",          "Speech"),
        new FeatureDefinition("speech.next_word",     "",                "Next word",              "Speech"),
        new FeatureDefinition("speech.prev_line",     "",                "Previous line",          "Speech"),
        new FeatureDefinition("speech.next_line",     "",                "Next line",              "Speech"),
        new FeatureDefinition("speech.prev_sentence", "",                "Previous sentence",      "Speech"),
        new FeatureDefinition("speech.next_sentence", "",                "Next sentence",          "Speech"),
        new FeatureDefinition("speech.prev_paragraph","",                "Previous paragraph",     "Speech"),
        new FeatureDefinition("speech.next_paragraph","",                "Next paragraph",         "Speech"),
        new FeatureDefinition("speech.rate_up",       "",                "Increase rate",          "Speech"),
        new FeatureDefinition("speech.rate_down",     "",                "Decrease rate",          "Speech"),
        new FeatureDefinition("speech.rate_reset",    "",                "Reset rate",             "Speech"),
        new FeatureDefinition("speech.volume_up",     "",                "Increase volume",        "Speech"),
        new FeatureDefinition("speech.volume_down",   "",                "Decrease volume",        "Speech"),
        new FeatureDefinition("speech.volume_reset",  "",                "Reset volume",           "Speech"),
        new FeatureDefinition("speech.settings",      "",                "Speech settings",        "Speech"),

        // Scan
        new FeatureDefinition("scan.scan",            "Ctrl+Shift+G",    "Scan document",          "Scan"),
        new FeatureDefinition("scan.camera",          "",                "Camera capture",         "Scan"),
        new FeatureDefinition("scan.ocr_page",        "Ctrl+Shift+O",    "OCR current page",       "Scan"),
        new FeatureDefinition("scan.ocr_all",         "",                "OCR all pages",          "Scan"),

        // Tools
        new FeatureDefinition("tools.spell_check",    "F7",              "Spell check",            "Tools"),
        new FeatureDefinition("tools.grammar",        "",                "Grammar check",          "Tools"),
        new FeatureDefinition("tools.dictionary",     "Ctrl+Shift+D",    "Dictionary lookup",      "Tools"),
        new FeatureDefinition("format.describe_image","",                "Describe image with AI", "Format"),
        new FeatureDefinition("tools.autocorrect",    "",                "Autocorrect settings",   "Tools"),
        new FeatureDefinition("tools.autocorrect_add","Ctrl+Space",      "Add autocorrect entry for word at caret", "Tools"),
        new FeatureDefinition("tools.keyboard_manager","Ctrl+Alt+K",     "Keyboard manager",       "Tools"),
        new FeatureDefinition("tools.scanner_diagnostics", "", "Scanner Diagnostics", "Tools"),
        new FeatureDefinition("tools.preferences",    "",                "Preferences",            "Tools"),
        new FeatureDefinition("tools.sort_lines",     "",                "Sort lines",             "Tools"),

        // Review
        new FeatureDefinition("review.comment_insert","",                "Insert comment",         "Review"),
        new FeatureDefinition("review.comment_next",  "",                "Next comment",           "Review"),
        new FeatureDefinition("review.comment_prev",  "",                "Previous comment",       "Review"),
        new FeatureDefinition("review.comment_list",  "",                "Comment list",           "Review"),

        // Help
        new FeatureDefinition("help.manual",          "F1",              "Help manual",            "Help"),
        new FeatureDefinition("help.keyboard",        "",                "Keyboard shortcuts",     "Help"),
        new FeatureDefinition("help.release_notes",   "",                "Release notes",          "Help"),
        new FeatureDefinition("help.check_for_updates","",               "Check for updates",      "Help"),
        new FeatureDefinition("help.about",           "",                "About",                  "Help"),
        // -- additional menu items (no default chord; assignable in Keyboard Manager) --
        new FeatureDefinition("view.toolbar.standard",   "", "Toggle Standard toolbar",   "View"),
        new FeatureDefinition("view.toolbar.formatting", "", "Toggle Formatting toolbar", "View"),
        new FeatureDefinition("view.status_bar",         "", "Toggle Status bar",         "View"),
        new FeatureDefinition("view.sidebar",            "", "Toggle Page sidebar",       "View"),
        new FeatureDefinition("view.continuous",         "", "Toggle Continuous view",    "View"),
        new FeatureDefinition("view.text_only",          "", "Text-only view",            "View"),
        new FeatureDefinition("view.image_only",         "", "Image-only view",           "View"),
        new FeatureDefinition("view.both",               "", "Text and image view",       "View"),
        new FeatureDefinition("view.navigation",         "", "Toggle Navigation panel",   "View"),
        new FeatureDefinition("view.template.default",       "", "Default template",        "View"),
        new FeatureDefinition("view.template.low_vision",    "", "Low Vision template",     "View"),
        new FeatureDefinition("view.template.dyslexia",      "", "Dyslexia template",       "View"),
        new FeatureDefinition("view.template.high_contrast", "", "High Contrast template",  "View"),
        new FeatureDefinition("view.template.screen_reader", "", "Screen Reader template",  "View"),
        new FeatureDefinition("edit.paste_special",      "",      "Paste special",        "Edit"),
        new FeatureDefinition("edit.goto_line",          "",      "Go to line",           "Edit"),
        new FeatureDefinition("edit.select_current_page","",      "Select current page",  "Edit"),
        new FeatureDefinition("edit.select_prev_page",   "",      "Select previous page", "Edit"),
        new FeatureDefinition("edit.select_next_page",   "",      "Select next page",     "Edit"),
        new FeatureDefinition("edit.select_page_range",  "",      "Select page range",    "Edit"),
        new FeatureDefinition("edit.select_all_pages",   "",      "Select all pages",     "Edit"),
        new FeatureDefinition("edit.select_marked",      "",      "Select marked",        "Edit"),
        new FeatureDefinition("insert.hyperlink",        "Ctrl+K", "Insert hyperlink",    "Insert"),
        new FeatureDefinition("insert.symbol",           "",       "Insert symbol",       "Insert"),
        new FeatureDefinition("insert.equation",         "",       "Insert equation",     "Insert"),
        new FeatureDefinition("insert.object",           "",       "Insert object",       "Insert"),
        new FeatureDefinition("insert.footnote",         "",       "Insert footnote",     "Insert"),
        new FeatureDefinition("insert.endnote",          "",       "Insert endnote",      "Insert"),
        new FeatureDefinition("insert.header_footer",    "",       "Header and footer",   "Insert"),
        new FeatureDefinition("insert.toc",              "",       "Table of contents",   "Insert"),
        new FeatureDefinition("insert.manage_bookmarks", "",       "Manage bookmarks",    "Insert"),
        new FeatureDefinition("format.text_color",       "",  "Text colour",         "Format"),
        new FeatureDefinition("format.highlight",        "",  "Highlight",           "Format"),
        new FeatureDefinition("format.borders",          "",  "Borders and shading", "Format"),
        new FeatureDefinition("format.tabs",             "",  "Tabs",                "Format"),
        new FeatureDefinition("format.language",         "",  "Language",            "Format"),
        new FeatureDefinition("format.case.upper",       "",  "UPPERCASE",           "Format"),
        new FeatureDefinition("format.case.lower",       "",  "lowercase",           "Format"),
        new FeatureDefinition("format.case.title",       "",  "Title Case",          "Format"),
        new FeatureDefinition("format.case.sentence",    "",  "Sentence case",       "Format"),
        new FeatureDefinition("format.case.toggle",      "Shift+F3", "Toggle case",   "Format"),
        new FeatureDefinition("pages.set_marker",        "Ctrl+M", "Set page marker", "Pages"),
        new FeatureDefinition("pages.copy",              "",  "Copy page",            "Pages"),
        new FeatureDefinition("pages.reorder",           "",  "Reorder pages",        "Pages"),
        new FeatureDefinition("speech.prev_char",        "Alt+Left",  "Previous character", "Speech"),
        new FeatureDefinition("speech.next_char",        "Alt+Right", "Next character",     "Speech"),
        new FeatureDefinition("speech.pitch_up",         "Ctrl+Alt+OemCloseBrackets", "Increase pitch", "Speech"),
        new FeatureDefinition("speech.pitch_down",       "Ctrl+Alt+OemOpenBrackets",  "Decrease pitch", "Speech"),
        new FeatureDefinition("speech.pitch_reset",      "",  "Reset pitch",          "Speech"),
        new FeatureDefinition("speech.save_as_audio",    "",  "Save book as audio",   "Speech"),
        new FeatureDefinition("speech.batch_audio",      "",  "Batch convert audio",  "Speech"),
        new FeatureDefinition("scan.scan_only",          "",  "Scan only",            "Scan"),
        new FeatureDefinition("scan.scan_and_recognize", "",  "Scan and recognize",   "Scan"),
        new FeatureDefinition("scan.recognize",          "",  "Recognize pages",      "Scan"),
        new FeatureDefinition("scan.before",             "",  "Scan before page",     "Scan"),
        new FeatureDefinition("scan.after",              "",  "Scan after page",      "Scan"),
        new FeatureDefinition("scan.at_begin",           "",  "Scan at beginning",    "Scan"),
        new FeatureDefinition("scan.at_end",             "",  "Scan at end",          "Scan"),
        new FeatureDefinition("scan.ocr_languages",      "",  "Manage OCR languages", "Scan"),
        new FeatureDefinition("tools.clips_insert",      "",  "Insert clip",          "Tools"),
        new FeatureDefinition("tools.clips_manage",      "",  "Manage clips",         "Tools"),
        new FeatureDefinition("tools.ai_assistant",      "",  "AI Assistant",         "Tools"),
        new FeatureDefinition("tools.plugin_manager",    "",  "Plugin Manager",       "Tools"),

        // Additions catching up with recent menu additions (2026-06-30 → 2026-07-01):
        new FeatureDefinition("file.batch_document_convert", "", "Batch document convert",     "File"),
        new FeatureDefinition("file.split_and_convert",      "", "Split and convert",          "File"),
        new FeatureDefinition("help.quick_start",            "", "Quick start guide",          "Help"),
        new FeatureDefinition("speech.next_page",            "", "Read next page (speech)",    "Speech"),
        new FeatureDefinition("speech.prev_page",            "", "Read previous page (speech)","Speech"),
        // Heading-level navigation (Pages ▸ Navigate by Heading — v2.15.29):
        new FeatureDefinition("navigate.heading_1_next",     "Alt+D1",       "Next heading 1",     "Pages"),
        new FeatureDefinition("navigate.heading_2_next",     "Alt+D2",       "Next heading 2",     "Pages"),
        new FeatureDefinition("navigate.heading_3_next",     "Alt+D3",       "Next heading 3",     "Pages"),
        new FeatureDefinition("navigate.heading_4_next",     "Alt+D4",       "Next heading 4",     "Pages"),
        new FeatureDefinition("navigate.heading_5_next",     "Alt+D5",       "Next heading 5",     "Pages"),
        new FeatureDefinition("navigate.heading_6_next",     "Alt+D6",       "Next heading 6",     "Pages"),
        new FeatureDefinition("navigate.heading_1_prev",     "Alt+Shift+D1", "Previous heading 1", "Pages"),
        new FeatureDefinition("navigate.heading_2_prev",     "Alt+Shift+D2", "Previous heading 2", "Pages"),
        new FeatureDefinition("navigate.heading_3_prev",     "Alt+Shift+D3", "Previous heading 3", "Pages"),
        new FeatureDefinition("navigate.heading_4_prev",     "Alt+Shift+D4", "Previous heading 4", "Pages"),
        new FeatureDefinition("navigate.heading_5_prev",     "Alt+Shift+D5", "Previous heading 5", "Pages"),
        new FeatureDefinition("navigate.heading_6_prev",     "Alt+Shift+D6", "Previous heading 6", "Pages"),
        // Browse mode (Quill-style Quick Nav — v2.15.29):
        new FeatureDefinition("navigate.toggle_browse_mode", "Ctrl+Shift+OemTilde", "Toggle browse mode", "View"),
        // Heading-structure linter (v2.15.29):
        new FeatureDefinition("review.heading_lint",         "", "Check heading structure",    "Review"),
    };

    // Group features by their category for tree display.
    public static IReadOnlyDictionary<string, IReadOnlyList<FeatureDefinition>> ByCategory
        => All.GroupBy(f => f.Category)
              .ToDictionary(g => g.Key,
                            g => (IReadOnlyList<FeatureDefinition>)g.ToList());

    // Quick lookup by name.
    public static FeatureDefinition? Find(string name)
        => All.FirstOrDefault(f => f.Name.Equals(name, StringComparison.OrdinalIgnoreCase));
}

// ── Keyboard manager ──────────────────────────────────────────────────────────

public class KeyboardManager
{
    private Dictionary<string, string> _chords = new(StringComparer.OrdinalIgnoreCase);
    private Dictionary<string, string> _dispatch = new(StringComparer.OrdinalIgnoreCase);

    private readonly PreferencesDb? _db;
    private int _profileId;

    public KeyboardManager(PreferencesDb? db = null, int profileId = 1)
    {
        _db        = db;
        _profileId = profileId;
        Reload();
    }

    public void Reload(int? profileId = null)
    {
        if (profileId.HasValue) _profileId = profileId.Value;

        _chords = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var f in FeatureRegistry.All)
            if (!string.IsNullOrEmpty(f.DefaultChord))
                _chords[f.Name] = f.DefaultChord;

        if (_db is not null)
        {
            try
            {
                foreach (var (feature, chord) in _db.GetKeyboardBindings(_profileId))
                    _chords[feature] = chord;
            }
            catch { }
        }

        _dispatch = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var (feature, chord) in _chords)
            if (!string.IsNullOrEmpty(chord))
                _dispatch[chord] = feature;
    }

    // ── Queries ───────────────────────────────────────────────────────────────

    public string GetChord(string featureName)
        => _chords.TryGetValue(featureName, out var c) ? c : string.Empty;

    public string? Dispatch(KeyEventArgs e)
    {
        var chord = BuildChord(e);
        return string.IsNullOrEmpty(chord) ? null
            : _dispatch.TryGetValue(chord, out var f) ? f : null;
    }

    public string? ConflictsWith(string chord, string excludeFeature)
    {
        if (string.IsNullOrEmpty(chord)) return null;
        if (_dispatch.TryGetValue(chord, out var f) &&
            !f.Equals(excludeFeature, StringComparison.OrdinalIgnoreCase))
            return f;
        return null;
    }

    public IReadOnlyDictionary<string, string> AllBindings => _chords;
    public int ActiveProfileId => _profileId;

    // ── Mutations (write to DB + reload) ──────────────────────────────────────

    public void SetChord(string feature, string chord, int profileId)
    {
        _db?.SetKeyboardBinding(profileId, feature, chord);
        Reload(profileId);
    }

    public void ResetChord(string feature, int profileId)
    {
        var defaultChord = FeatureRegistry.Find(feature)?.DefaultChord ?? string.Empty;
        _db?.SetKeyboardBinding(profileId, feature, defaultChord);
        Reload(profileId);
    }

    // ── Chord builder / parser ────────────────────────────────────────────────

    public static string BuildChord(KeyEventArgs e)
    {
        var parts = new List<string>();
        if (e.KeyboardDevice.IsKeyDown(Key.LeftCtrl)  || e.KeyboardDevice.IsKeyDown(Key.RightCtrl))
            parts.Add("Ctrl");
        if (e.KeyboardDevice.IsKeyDown(Key.LeftShift) || e.KeyboardDevice.IsKeyDown(Key.RightShift))
            parts.Add("Shift");
        if (e.KeyboardDevice.IsKeyDown(Key.LeftAlt)   || e.KeyboardDevice.IsKeyDown(Key.RightAlt))
            parts.Add("Alt");

        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        if (key is Key.LeftCtrl or Key.RightCtrl or Key.LeftShift or Key.RightShift
                or Key.LeftAlt  or Key.RightAlt  or Key.LWin      or Key.RWin)
            return string.Empty; // pure modifier press — not a chord

        parts.Add(KeyName(key));
        return string.Join("+", parts);
    }

    public static KeyGesture? ParseChord(string chord)
    {
        if (string.IsNullOrWhiteSpace(chord)) return null;
        var parts     = chord.Split('+');
        var modifiers = ModifierKeys.None;
        Key key       = Key.None;
        foreach (var p in parts)
        {
            switch (p.Trim().ToLowerInvariant())
            {
                case "ctrl":  modifiers |= ModifierKeys.Control; break;
                case "shift": modifiers |= ModifierKeys.Shift;   break;
                case "alt":   modifiers |= ModifierKeys.Alt;     break;
                default:
                    key = ParseKey(p.Trim());
                    break;
            }
        }
        if (key == Key.None) return null;
        try { return new KeyGesture(key, modifiers); }
        catch { return null; }
    }

    private static string KeyName(Key key) => key switch
    {
        Key.D0 => "D0", Key.D1 => "D1", Key.D2 => "D2", Key.D3 => "D3",
        Key.D4 => "D4", Key.D5 => "D5", Key.D6 => "D6", Key.D7 => "D7",
        Key.D8 => "D8", Key.D9 => "D9",
        Key.NumPad0 => "NumPad0", Key.NumPad1 => "NumPad1", Key.NumPad2 => "NumPad2",
        Key.NumPad3 => "NumPad3", Key.NumPad4 => "NumPad4", Key.NumPad5 => "NumPad5",
        Key.NumPad6 => "NumPad6", Key.NumPad7 => "NumPad7", Key.NumPad8 => "NumPad8",
        Key.NumPad9 => "NumPad9",
        Key.OemPlus   => "OemPlus",
        Key.OemMinus  => "OemMinus",
        Key.OemComma  => "OemComma",
        Key.OemPeriod => "OemPeriod",
        Key.Oem2      => "OemSlash",
        Key.OemSemicolon => "OemSemicolon",
        Key.Escape    => "Escape",
        Key.Return    => "Return",
        Key.Tab       => "Tab",
        Key.Space     => "Space",
        Key.Back      => "Back",
        Key.Delete    => "Delete",
        Key.Insert    => "Insert",
        Key.Home      => "Home",
        Key.End       => "End",
        Key.Prior     => "PageUp",
        Key.Next      => "PageDown",
        Key.Up        => "Up",   Key.Down  => "Down",
        Key.Left      => "Left", Key.Right => "Right",
        Key.Pause     => "Pause",
        Key.F1  => "F1",  Key.F2  => "F2",  Key.F3  => "F3",  Key.F4  => "F4",
        Key.F5  => "F5",  Key.F6  => "F6",  Key.F7  => "F7",  Key.F8  => "F8",
        Key.F9  => "F9",  Key.F10 => "F10", Key.F11 => "F11", Key.F12 => "F12",
        _ => key.ToString(),
    };

    private static Key ParseKey(string s) => s.ToUpperInvariant() switch
    {
        "D0" => Key.D0, "D1" => Key.D1, "D2" => Key.D2, "D3" => Key.D3,
        "D4" => Key.D4, "D5" => Key.D5, "D6" => Key.D6, "D7" => Key.D7,
        "D8" => Key.D8, "D9" => Key.D9,
        "NUMPAD0" => Key.NumPad0, "NUMPAD1" => Key.NumPad1,
        "NUMPAD2" => Key.NumPad2, "NUMPAD3" => Key.NumPad3,
        "NUMPAD4" => Key.NumPad4, "NUMPAD5" => Key.NumPad5,
        "NUMPAD6" => Key.NumPad6, "NUMPAD7" => Key.NumPad7,
        "NUMPAD8" => Key.NumPad8, "NUMPAD9" => Key.NumPad9,
        "OEMPLUS"    => Key.OemPlus,
        "OEMMINUS"   => Key.OemMinus,
        "OEMCOMMA"   => Key.OemComma,
        "OEMPERIOD"  => Key.OemPeriod,
        "OEMSLASH"   => Key.Oem2,
        "OEMSEMICOLON" => Key.OemSemicolon,
        "ESCAPE"     => Key.Escape,
        "RETURN"     => Key.Return,
        "ENTER"      => Key.Return,
        "TAB"        => Key.Tab,
        "SPACE"      => Key.Space,
        "BACK"       => Key.Back,
        "BACKSPACE"  => Key.Back,
        "DELETE"     => Key.Delete,
        "INSERT"     => Key.Insert,
        "HOME"       => Key.Home,
        "END"        => Key.End,
        "PAGEUP"     => Key.Prior,
        "PAGEDOWN"   => Key.Next,
        "UP"         => Key.Up,   "DOWN"  => Key.Down,
        "LEFT"       => Key.Left, "RIGHT" => Key.Right,
        "PAUSE"      => Key.Pause,
        "F1"  => Key.F1,  "F2"  => Key.F2,  "F3"  => Key.F3,  "F4"  => Key.F4,
        "F5"  => Key.F5,  "F6"  => Key.F6,  "F7"  => Key.F7,  "F8"  => Key.F8,
        "F9"  => Key.F9,  "F10" => Key.F10, "F11" => Key.F11, "F12" => Key.F12,
        "ALT+F4" => Key.F4, // special case — handled via modifiers separately
        _ => Enum.TryParse<Key>(s, true, out var k) ? k : Key.None,
    };
}
