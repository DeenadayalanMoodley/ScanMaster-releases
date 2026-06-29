// Hosts a native Win32 SysListView32 (via System.Windows.Forms.ListView
// inside WindowsFormsHost) and mirrors a WPF ObservableCollection<T>
// into it. This is what the user-facing dialogs use when they want
// "the same listview HWND class as File Explorer" — Explorer-grade
// keyboard behaviour, real column headers, screen-reader-friendly
// ListView UIA role.
//
// Usage from a dialog:
//
//     var lv = new NativeListView<MyItem>(
//         host: FileListHost,                       // the <WindowsFormsHost> in XAML
//         source: _items,
//         columns: new[] { ("File", 260), ("Status", 140) },
//         rowText: item => new[] { item.Name, item.Status },
//         accessibleName: "Selected files");
//     lv.ItemActivated += item => OpenItem(item);
//
// The host is a single <WindowsFormsHost x:Name="FileListHost"/> placed
// wherever you'd normally put a <ListView>. We keep references to both
// the WinForms ListView (so callers can tweak it) and the ObservableCollection
// (so caller mutations re-render automatically).

using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using System.Windows.Forms.Integration;
using WinForms = System.Windows.Forms;

namespace ScanMaster.App.Controls;

public sealed class NativeListView<T> where T : class
{
    /// <summary>The underlying WinForms control. Exposed so callers can
    /// hook native-only behaviours (custom drawing, header click, etc.).
    /// Most callers won't need this.</summary>
    public WinForms.ListView Native { get; }

    /// <summary>Fired when the user double-clicks a row or presses Enter
    /// on it. Argument is the row's data item.</summary>
    public event Action<T>? ItemActivated;

    private readonly ObservableCollection<T> _source;
    private readonly Func<T, string[]> _rowText;
    private readonly Dictionary<T, WinForms.ListViewItem> _map = new();

    public NativeListView(
        WindowsFormsHost host,
        ObservableCollection<T> source,
        (string Header, int Width)[] columns,
        Func<T, string[]> rowText,
        string? accessibleName = null)
    {
        _source  = source;
        _rowText = rowText;

        Native = new WinForms.ListView
        {
            View                    = WinForms.View.Details,
            FullRowSelect           = true,
            HideSelection           = false,
            MultiSelect             = true,
            GridLines               = false,
            HeaderStyle             = WinForms.ColumnHeaderStyle.Nonclickable,
            Dock                    = WinForms.DockStyle.Fill,
            AccessibleName          = accessibleName,
            AccessibleRole          = WinForms.AccessibleRole.List,
            // Native ComCtl32 v6 visuals (Explorer-style alternating-row
            // shading and selection highlight). Without this we'd get the
            // older "classic" Win32 look.
            OwnerDraw               = false,
        };
        foreach (var (header, width) in columns)
            Native.Columns.Add(header, width);

        Native.ItemActivate += (_, _) =>
        {
            var sel = Native.SelectedItems;
            if (sel.Count > 0 && sel[0].Tag is T item)
                ItemActivated?.Invoke(item);
        };

        host.Child = Native;

        // Initial fill + per-item PropertyChanged subscriptions.
        Rebuild();
        _source.CollectionChanged += OnSourceChanged;
    }

    // ── Source synchronisation ─────────────────────────────────────────────────

    private void OnSourceChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        // Full rebuild on Reset (Clear()), Move, or anything unusual. For
        // simple Add/Remove we patch the visible list in place to preserve
        // the user's scroll position and selection.
        switch (e.Action)
        {
            case NotifyCollectionChangedAction.Add:
                if (e.NewItems is not null)
                    foreach (T item in e.NewItems) Insert(item, e.NewStartingIndex);
                break;
            case NotifyCollectionChangedAction.Remove:
                if (e.OldItems is not null)
                    foreach (T item in e.OldItems) RemoveOne(item);
                break;
            case NotifyCollectionChangedAction.Replace:
            case NotifyCollectionChangedAction.Move:
            case NotifyCollectionChangedAction.Reset:
            default:
                Rebuild();
                break;
        }
    }

    private void Rebuild()
    {
        Native.BeginUpdate();
        try
        {
            // Unhook old subscriptions before clearing the row map.
            foreach (var key in _map.Keys)
                if (key is INotifyPropertyChanged inpc)
                    inpc.PropertyChanged -= OnItemPropertyChanged;
            _map.Clear();
            Native.Items.Clear();

            foreach (var item in _source) Append(item);
        }
        finally { Native.EndUpdate(); }
    }

    private WinForms.ListViewItem Append(T item)
    {
        var texts = _rowText(item);
        var lvi   = new WinForms.ListViewItem(texts) { Tag = item };
        _map[item] = lvi;
        Native.Items.Add(lvi);
        if (item is INotifyPropertyChanged inpc) inpc.PropertyChanged += OnItemPropertyChanged;
        return lvi;
    }

    private void Insert(T item, int index)
    {
        var texts = _rowText(item);
        var lvi   = new WinForms.ListViewItem(texts) { Tag = item };
        _map[item] = lvi;
        if (index < 0 || index >= Native.Items.Count) Native.Items.Add(lvi);
        else                                          Native.Items.Insert(index, lvi);
        if (item is INotifyPropertyChanged inpc) inpc.PropertyChanged += OnItemPropertyChanged;
    }

    private void RemoveOne(T item)
    {
        if (!_map.TryGetValue(item, out var lvi)) return;
        if (item is INotifyPropertyChanged inpc) inpc.PropertyChanged -= OnItemPropertyChanged;
        Native.Items.Remove(lvi);
        _map.Remove(item);
    }

    private void OnItemPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (sender is T item) Refresh(item);
    }

    /// <summary>Re-render a single row's text. Call this from a mutation
    /// path that doesn't go through INotifyPropertyChanged.</summary>
    public void Refresh(T item)
    {
        if (!_map.TryGetValue(item, out var lvi)) return;
        var texts = _rowText(item);
        for (int i = 0; i < texts.Length && i < lvi.SubItems.Count; i++)
            lvi.SubItems[i].Text = texts[i];
        for (int i = lvi.SubItems.Count; i < texts.Length; i++)
            lvi.SubItems.Add(texts[i]);
    }

    // ── Selection helpers ──────────────────────────────────────────────────────

    /// <summary>Returns the currently selected items in selection order.</summary>
    public IList<T> GetSelected()
        => Native.SelectedItems
                 .Cast<WinForms.ListViewItem>()
                 .Select(lvi => (T)lvi.Tag!)
                 .ToList();

    /// <summary>Replaces the current selection with the supplied items.</summary>
    public void SetSelected(IEnumerable<T> items)
    {
        var wanted = new HashSet<T>(items);
        foreach (var lvi in Native.Items.Cast<WinForms.ListViewItem>())
            lvi.Selected = lvi.Tag is T t && wanted.Contains(t);
    }
}
