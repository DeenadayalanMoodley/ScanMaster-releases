// Keyboard manager — mirrors scan_master/keyboard_manager.py.
// Maps feature names (e.g. "format.bold") to key chords ("Ctrl+B").
// Profiles stored in SQLite keyboard_profiles + keyboard_bindings tables.

using System;
using System.Collections.Generic;
using System.Windows.Input;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Input;

/// <summary>All registered features with their default key chords.</summary>
public record FeatureDefinition(string Name, string DefaultChord, string Description);

public static class FeatureRegistry
{
    public static readonly IReadOnlyList<FeatureDefinition> All = new[]
    {
        // File
        new FeatureDefinition("file.new",         "Ctrl+N",       "New document"),
        new FeatureDefinition("file.open",         "Ctrl+O",       "Open document"),
        new FeatureDefinition("file.save",         "Ctrl+S",       "Save"),
        new FeatureDefinition("file.save_as",      "Ctrl+Shift+S", "Save As"),
        new FeatureDefinition("file.print",        "Ctrl+P",       "Print"),
        new FeatureDefinition("file.close_tab",    "Ctrl+W",       "Close tab"),

        // Edit
        new FeatureDefinition("edit.undo",         "Ctrl+Z",       "Undo"),
        new FeatureDefinition("edit.redo",         "Ctrl+Y",       "Redo"),
        new FeatureDefinition("edit.cut",          "Ctrl+X",       "Cut"),
        new FeatureDefinition("edit.copy",         "Ctrl+C",       "Copy"),
        new FeatureDefinition("edit.paste",        "Ctrl+V",       "Paste"),
        new FeatureDefinition("edit.select_all",   "Ctrl+A",       "Select All"),
        new FeatureDefinition("edit.find",         "Ctrl+F",       "Find"),
        new FeatureDefinition("edit.replace",      "Ctrl+H",       "Replace"),

        // Format
        new FeatureDefinition("format.bold",       "Ctrl+B",       "Bold"),
        new FeatureDefinition("format.italic",     "Ctrl+I",       "Italic"),
        new FeatureDefinition("format.underline",  "Ctrl+U",       "Underline"),
        new FeatureDefinition("format.heading1",   "Ctrl+1",       "Heading 1"),
        new FeatureDefinition("format.heading2",   "Ctrl+2",       "Heading 2"),
        new FeatureDefinition("format.heading3",   "Ctrl+3",       "Heading 3"),
        new FeatureDefinition("format.normal",     "Ctrl+0",       "Normal paragraph"),

        // View
        new FeatureDefinition("view.zoom_in",      "Ctrl+OemPlus",  "Zoom in"),
        new FeatureDefinition("view.zoom_out",     "Ctrl+OemMinus", "Zoom out"),
        new FeatureDefinition("view.zoom_reset",   "Ctrl+D0",       "Reset zoom"),

        // Speech
        new FeatureDefinition("speech.read_all",       "Ctrl+F5",  "Read all"),
        new FeatureDefinition("speech.read_selection", "F5",       "Read selection"),
        new FeatureDefinition("speech.stop",           "Escape",   "Stop speech"),
        new FeatureDefinition("speech.read_word",      "Ctrl+F6",  "Read word"),
        new FeatureDefinition("speech.read_line",      "Ctrl+F7",  "Read line"),

        // Scan
        new FeatureDefinition("scan.scan",             "Ctrl+Shift+G", "Scan document"),
        new FeatureDefinition("scan.ocr_page",         "Ctrl+Shift+O", "OCR current page"),
    };
}

/// <summary>Active chord → feature name mapping, loaded from a SQLite profile.</summary>
public class KeyboardManager
{
    // feature name → chord string
    private readonly Dictionary<string, string> _chords = new(StringComparer.OrdinalIgnoreCase);
    // chord string → feature name (reverse lookup)
    private readonly Dictionary<string, string> _dispatch = new(StringComparer.OrdinalIgnoreCase);

    public KeyboardManager(PreferencesDb? db = null, int profileId = 1)
    {
        // Load defaults
        foreach (var f in FeatureRegistry.All)
            _chords[f.Name] = f.DefaultChord;

        // Override with DB bindings
        if (db is not null)
        {
            try
            {
                foreach (var (feature, chord) in db.GetKeyboardBindings(profileId))
                    _chords[feature] = chord;
            }
            catch { /* DB not yet populated */ }
        }

        // Build reverse map
        foreach (var (feature, chord) in _chords)
            _dispatch[chord] = feature;
    }

    /// <summary>Get the chord for a feature name.</summary>
    public string GetChord(string featureName)
        => _chords.TryGetValue(featureName, out var c) ? c : string.Empty;

    /// <summary>Get the feature name for a keyboard event, or null.</summary>
    public string? Dispatch(KeyEventArgs e)
    {
        var chord = BuildChord(e);
        return _dispatch.TryGetValue(chord, out var feature) ? feature : null;
    }

    public IReadOnlyDictionary<string, string> AllBindings => _chords;

    // -----------------------------------------------------------------
    // Chord builder
    // -----------------------------------------------------------------

    public static string BuildChord(KeyEventArgs e)
    {
        var parts = new List<string>();
        if (e.KeyboardDevice.IsKeyDown(Key.LeftCtrl)  ||
            e.KeyboardDevice.IsKeyDown(Key.RightCtrl))  parts.Add("Ctrl");
        if (e.KeyboardDevice.IsKeyDown(Key.LeftShift) ||
            e.KeyboardDevice.IsKeyDown(Key.RightShift)) parts.Add("Shift");
        if (e.KeyboardDevice.IsKeyDown(Key.LeftAlt)   ||
            e.KeyboardDevice.IsKeyDown(Key.RightAlt))   parts.Add("Alt");

        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        parts.Add(KeyToString(key));
        return string.Join("+", parts);
    }

    private static string KeyToString(Key key) => key switch
    {
        Key.D0 => "D0", Key.D1 => "D1", Key.D2 => "D2", Key.D3 => "D3",
        Key.D4 => "D4", Key.D5 => "D5", Key.D6 => "D6", Key.D7 => "D7",
        Key.D8 => "D8", Key.D9 => "D9",
        Key.OemPlus  => "OemPlus",
        Key.OemMinus => "OemMinus",
        Key.Escape   => "Escape",
        Key.Return   => "Return",
        Key.Tab      => "Tab",
        Key.Delete   => "Delete",
        Key.Insert   => "Insert",
        Key.Home     => "Home",
        Key.End      => "End",
        Key.Prior    => "PageUp",
        Key.Next     => "PageDown",
        Key.Up       => "Up",  Key.Down  => "Down",
        Key.Left     => "Left",Key.Right => "Right",
        Key.F1  => "F1",  Key.F2  => "F2",  Key.F3  => "F3",
        Key.F4  => "F4",  Key.F5  => "F5",  Key.F6  => "F6",
        Key.F7  => "F7",  Key.F8  => "F8",  Key.F9  => "F9",
        Key.F10 => "F10", Key.F11 => "F11", Key.F12 => "F12",
        _ => key.ToString(),
    };
}
