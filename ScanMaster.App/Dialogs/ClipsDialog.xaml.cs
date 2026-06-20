using System;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Clips;

namespace ScanMaster.App.Dialogs;

public partial class ClipsDialog : Window
{
    private readonly ClipStore _store;
    private string? _selectedId;
    private bool _suppressEvents;

    /// <summary>Raised when user clicks Insert — passes the clip content.</summary>
    public event Action<string>? InsertRequested;

    /// <summary>If true, dialog was opened in "pick" mode (Insert Clip menu item).</summary>
    public bool InsertMode { get; init; }

    public ClipsDialog(ClipStore store)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "clips");
        _store = store;
        RefreshCategories();
        RefreshList(null);

        Loaded += (_, _) =>
        {
            if (InsertMode)
            {
                Title = "Insert Clip";
                InsertBtn.IsDefault = true;
            }
            SearchBox.Focus();
        };
    }

    private void RefreshCategories()
    {
        var categories = _store.Categories.ToList();
        CategoryCombo.Items.Clear();
        CategoryCombo.Items.Add("General");
        foreach (var cat in categories.Where(c => c != "General"))
            CategoryCombo.Items.Add(cat);
    }

    private void RefreshList(string? filter)
    {
        _suppressEvents = true;
        ClipList.Items.Clear();

        var clips = string.IsNullOrWhiteSpace(filter)
            ? _store.All
            : _store.Search(filter);

        foreach (var c in clips.OrderBy(c => c.Category).ThenBy(c => c.Name))
            ClipList.Items.Add(new ClipItem(c.Id, $"{c.Name}  [{c.Category}]"));

        _suppressEvents = false;
    }

    private record ClipItem(string Id, string Display)
    {
        public override string ToString() => Display;
    }

    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        var text = SearchBox.Text.Trim();
        RefreshList(string.IsNullOrEmpty(text) ? null : text);
    }

    private void ClipList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressEvents) return;
        _selectedId = (ClipList.SelectedItem as ClipItem)?.Id;
        LoadClip(_selectedId);
        SaveBtn.IsEnabled   = _selectedId is not null;
        DeleteBtn.IsEnabled = _selectedId is not null;
        InsertBtn.IsEnabled = _selectedId is not null;
    }

    private void LoadClip(string? id)
    {
        if (id is null || _store.FindById(id) is not { } clip)
        {
            NameBox.Clear();
            CategoryCombo.Text = "General";
            ContentBox.Clear();
            return;
        }
        NameBox.Text = clip.Name;
        CategoryCombo.Text = clip.Category;
        ContentBox.Text = clip.Content;
    }

    private void New_Click(object sender, RoutedEventArgs e)
    {
        var clip = new Clip
        {
            Name     = "New Clip",
            Category = CategoryCombo.Text.Trim() is { Length: > 0 } cat ? cat : "General",
            Content  = "",
        };
        _store.Add(clip);
        RefreshCategories();
        RefreshList(null);
        _selectedId = clip.Id;
        // Select the new clip
        for (int i = 0; i < ClipList.Items.Count; i++)
        {
            if ((ClipList.Items[i] as ClipItem)?.Id == clip.Id)
            {
                ClipList.SelectedIndex = i;
                break;
            }
        }
        NameBox.Focus();
        NameBox.SelectAll();
    }

    private void Save_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedId is null) return;
        var name = NameBox.Text.Trim();
        if (string.IsNullOrEmpty(name))
        {
            MessageBox.Show("Clip name cannot be empty.", "Clips",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }

        var existing = _store.FindById(_selectedId);
        if (existing is null) return;

        _store.Update(existing with
        {
            Name     = name,
            Category = CategoryCombo.Text.Trim() is { Length: > 0 } cat ? cat : "General",
            Content  = ContentBox.Text,
        });

        RefreshCategories();
        RefreshList(SearchBox.Text.Trim() is { Length: > 0 } s ? s : null);
    }

    private void Delete_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedId is null) return;
        if (MessageBox.Show("Delete this clip?", "Confirm",
                MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;
        _store.Remove(_selectedId);
        _selectedId = null;
        RefreshList(null);
    }

    private void Insert_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedId is null) return;
        var clip = _store.FindById(_selectedId);
        if (clip is not null)
        {
            InsertRequested?.Invoke(clip.Content);
            if (InsertMode) Close();
        }
    }
}
