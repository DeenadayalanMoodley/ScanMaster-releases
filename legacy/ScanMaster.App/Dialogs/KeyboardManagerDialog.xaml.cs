using System;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using ScanMaster.App.Input;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class KeyboardManagerDialog : Window
{
    private readonly PreferencesDb   _db;
    private readonly KeyboardManager _km;
    private readonly System.Collections.Generic.IReadOnlyList<FeatureDefinition> _extraFeatures;

    private string? _selectedFeature;

    // Raised when the user commits a binding change so MainWindow can reload.
    public event Action? BindingsChanged;

    public KeyboardManagerDialog(PreferencesDb db, KeyboardManager km,
        System.Collections.Generic.IReadOnlyList<FeatureDefinition>? extraFeatures = null)
    {
        _db = db;
        _km = km;
        _extraFeatures = extraFeatures ?? System.Array.Empty<FeatureDefinition>();
        InitializeComponent();
        HelpDialog.BindF1(this, "keyboard_shortcuts");
        Loaded += OnLoaded;
    }

    // ── Init ──────────────────────────────────────────────────────────────────

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        BuildFeatureTree();
        RefreshProfileCombo();
        FeatureTree.Focus();
    }

    // ── Feature tree ──────────────────────────────────────────────────────────

    // Category display order — matches the actual menu bar left-to-right
    // (File / Edit / View / Insert / Format / Pages / Scan / Speech / Tools /
    // Review / Help). Any category not listed here (e.g. "Styles" for
    // dynamically-injected per-document styles) falls to the end,
    // alphabetically among themselves, so the tree stays deterministic.
    private static readonly string[] MenuCategoryOrder =
    {
        "File", "Edit", "View", "Insert", "Format", "Pages",
        "Scan", "Speech", "Tools", "Review", "Help",
    };

    private void BuildFeatureTree()
    {
        FeatureTree.Items.Clear();
        // Merge static registry with dynamic extras (e.g. per-document styles).
        var grouped = new System.Collections.Generic.Dictionary<string,
            System.Collections.Generic.List<FeatureDefinition>>(
                System.StringComparer.OrdinalIgnoreCase);
        foreach (var (c, fs) in FeatureRegistry.ByCategory)
            grouped[c] = fs.ToList();
        foreach (var ef in _extraFeatures)
        {
            if (!grouped.TryGetValue(ef.Category, out var list))
                grouped[ef.Category] = list = new System.Collections.Generic.List<FeatureDefinition>();
            list.Add(ef);
        }

        // Ordered iteration: menu-bar order first, then any leftover
        // categories alphabetically. Prevents "Edit" jumping above "File"
        // just because 'E' < 'F' alphabetically.
        var orderedCategories = MenuCategoryOrder
            .Where(c => grouped.ContainsKey(c))
            .Concat(grouped.Keys
                .Except(MenuCategoryOrder, System.StringComparer.OrdinalIgnoreCase)
                .OrderBy(c => c, System.StringComparer.OrdinalIgnoreCase));

        foreach (var cat in orderedCategories)
        {
            var features = grouped[cat];
            var catItem = new TreeViewItem
            {
                Header     = cat,
                FontWeight = FontWeights.SemiBold,
                IsExpanded = true,
            };
            foreach (var f in features)
            {
                var chord   = _km.GetChord(f.Name);
                var display = string.IsNullOrEmpty(chord)
                    ? f.Description
                    : $"{f.Description}  ({chord})";
                var item = new TreeViewItem { Header = display, Tag = f.Name };
                catItem.Items.Add(item);
            }
            FeatureTree.Items.Add(catItem);
        }
    }

    private void FeatureTree_SelectedItemChanged(object sender,
        RoutedPropertyChangedEventArgs<object> e)
    {
        if (e.NewValue is not TreeViewItem item) return;
        if (item.Tag is not string featureName)
        {
            ClearDetails();
            return;
        }

        _selectedFeature = featureName;

        var def = FeatureRegistry.Find(featureName);
        FeatureNameLabel.Text    = def?.Description ?? featureName;
        CurrentBindingBox.Text   = _km.GetChord(featureName);
        ConflictLabel.Visibility = Visibility.Collapsed;

        AddKeystrokeBtn.IsEnabled = true;
        ResetBtn.IsEnabled        = true;
        ClearBtn.IsEnabled        = !string.IsNullOrEmpty(CurrentBindingBox.Text);
    }

    private void ClearDetails()
    {
        _selectedFeature = null;

        FeatureNameLabel.Text    = "(select a feature)";
        CurrentBindingBox.Text   = string.Empty;
        ConflictLabel.Visibility = Visibility.Collapsed;

        AddKeystrokeBtn.IsEnabled = false;
        ResetBtn.IsEnabled        = false;
        ClearBtn.IsEnabled        = false;
    }

    // ── Key capture ───────────────────────────────────────────────────────────

    private void AddKeystroke_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedFeature is null) return;

        var dlg = new KeyCaptureDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var chord = dlg.CapturedChord;

        // Conflict check — warn but still save.
        var conflict = _km.ConflictsWith(chord, _selectedFeature);
        if (conflict is not null)
        {
            var conflictDef = FeatureRegistry.Find(conflict);
            ConflictLabel.Text       = $"⚠ Conflicts with: {conflictDef?.Description ?? conflict}";
            ConflictLabel.Visibility = Visibility.Visible;
        }
        else
        {
            ConflictLabel.Visibility = Visibility.Collapsed;
        }

        // Save immediately — no separate Save step needed.
        var profileId = _db.GetActiveProfileId();
        _km.SetChord(_selectedFeature, chord, profileId);
        CurrentBindingBox.Text = chord;
        ClearBtn.IsEnabled     = true;
        RefreshTreeItem(_selectedFeature);
        BindingsChanged?.Invoke();
    }

    // ── Binding buttons ───────────────────────────────────────────────────────

    private void Reset_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedFeature is null) return;
        var profileId    = _db.GetActiveProfileId();
        _km.ResetChord(_selectedFeature, profileId);
        var defaultChord = FeatureRegistry.Find(_selectedFeature)?.DefaultChord ?? string.Empty;
        CurrentBindingBox.Text   = defaultChord;
        ConflictLabel.Visibility = Visibility.Collapsed;
        ClearBtn.IsEnabled       = !string.IsNullOrEmpty(defaultChord);
        RefreshTreeItem(_selectedFeature);
        BindingsChanged?.Invoke();
    }

    private void Clear_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedFeature is null) return;
        var profileId = _db.GetActiveProfileId();
        _km.SetChord(_selectedFeature, string.Empty, profileId);
        CurrentBindingBox.Text   = string.Empty;
        ConflictLabel.Visibility = Visibility.Collapsed;
        ClearBtn.IsEnabled       = false;
        RefreshTreeItem(_selectedFeature);
        BindingsChanged?.Invoke();
    }

    // Update the tree item label to reflect the new chord.
    private void RefreshTreeItem(string featureName)
    {
        foreach (TreeViewItem catItem in FeatureTree.Items)
            foreach (TreeViewItem item in catItem.Items)
                if (item.Tag as string == featureName)
                {
                    var def   = FeatureRegistry.Find(featureName);
                    var chord = _km.GetChord(featureName);
                    item.Header = string.IsNullOrEmpty(chord)
                        ? def?.Description ?? featureName
                        : $"{def?.Description ?? featureName}  ({chord})";
                    return;
                }
    }

    // ── Profile management ────────────────────────────────────────────────────

    private void RefreshProfileCombo()
    {
        ProfileCombo.Items.Clear();
        var profiles = _db.GetKeyboardProfiles();
        var activeId = _db.GetActiveProfileId();
        foreach (var p in profiles)
            ProfileCombo.Items.Add(p);
        ProfileCombo.DisplayMemberPath = "Name";
        ProfileCombo.SelectedItem = ProfileCombo.Items
            .Cast<KeyboardProfile>().FirstOrDefault(p => p.Id == activeId)
            ?? ProfileCombo.Items.Cast<KeyboardProfile>().FirstOrDefault();
    }

    private void ProfileCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (ProfileCombo.SelectedItem is not KeyboardProfile p) return;
        _db.SetActiveProfileId(p.Id);
        _km.Reload(p.Id);
        BuildFeatureTree();
        if (_selectedFeature is not null)
            CurrentBindingBox.Text = _km.GetChord(_selectedFeature);
        BindingsChanged?.Invoke();
    }

    private void NewProfile_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new InputDialog("Profile name:", "New Profile") { Owner = this };
        if (dlg.ShowDialog() != true || string.IsNullOrWhiteSpace(dlg.Value)) return;

        var activeId = _db.GetActiveProfileId();
        var newId    = _db.CreateKeyboardProfile(dlg.Value.Trim());
        if (activeId > 0) _db.CopyKeyboardBindings(activeId, newId);
        _db.SetActiveProfileId(newId);
        _km.Reload(newId);
        RefreshProfileCombo();
        BuildFeatureTree();
        BindingsChanged?.Invoke();
    }

    private void DeleteProfile_Click(object sender, RoutedEventArgs e)
    {
        if (ProfileCombo.SelectedItem is not KeyboardProfile p) return;
        if (p.Name == "Default")
        {
            MessageBox.Show("The Default profile cannot be deleted.", "Delete Profile",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (MessageBox.Show($"Delete profile \"{p.Name}\"?", "Delete Profile",
            MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;

        _db.DeleteKeyboardProfile(p.Id);

        var defaultProfile = _db.GetKeyboardProfiles().FirstOrDefault(x => x.Name == "Default");
        if (defaultProfile is not null)
        {
            _db.SetActiveProfileId(defaultProfile.Id);
            _km.Reload(defaultProfile.Id);
        }
        RefreshProfileCombo();
        BuildFeatureTree();
        BindingsChanged?.Invoke();
    }

    // ── OK ────────────────────────────────────────────────────────────────────

    private void Ok_Click(object sender, RoutedEventArgs e)
        => DialogResult = true;
}
