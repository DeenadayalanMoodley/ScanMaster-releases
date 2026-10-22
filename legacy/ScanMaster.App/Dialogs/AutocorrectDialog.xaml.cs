using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using ScanMaster.App.Input;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Accessible CRUD manager for autocorrect rules (trigger → replacement).
/// Rules persist in the SQLite <c>autocorrect</c> table via <see cref="PreferencesDb"/>;
/// the live <see cref="AutocorrectManager"/> is reloaded after every change so the
/// editor picks up edits immediately.
/// </summary>
public partial class AutocorrectDialog : Window
{
    private readonly PreferencesDb      _db;
    private readonly AutocorrectManager _manager;

    private record Row(string Trigger, string Replacement);

    public AutocorrectDialog(PreferencesDb db, AutocorrectManager manager, string? initialTrigger = null)
    {
        _db      = db;
        _manager = manager;
        InitializeComponent();
        HelpDialog.BindF1(this, "autocorrect");
        RefreshList();

        if (!string.IsNullOrWhiteSpace(initialTrigger))
        {
            TriggerBox.Text = initialTrigger.Trim();
            Loaded += (_, _) => ReplacementBox.Focus();
        }
        else
        {
            Loaded += (_, _) => RuleList.Focus();
        }
    }

    private Row? SelectedRow => RuleList.SelectedItem as Row;

    private void RefreshList()
    {
        var keep = SelectedRow?.Trigger;
        RuleList.Items.Clear();
        foreach (var (trigger, replacement) in _db.GetAutocorrectRules())
            RuleList.Items.Add(new Row(trigger, replacement));

        if (keep is not null)
        {
            for (int i = 0; i < RuleList.Items.Count; i++)
                if (string.Equals((RuleList.Items[i] as Row)?.Trigger, keep, StringComparison.OrdinalIgnoreCase))
                {
                    RuleList.SelectedIndex = i;
                    break;
                }
        }
    }

    private void RuleList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        DeleteBtn.IsEnabled = SelectedRow is not null;
        if (SelectedRow is { } row)
        {
            TriggerBox.Text     = row.Trigger;
            ReplacementBox.Text = row.Replacement;
        }
    }

    private void RuleList_MouseDoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (SelectedRow is { } row) ReplacementBox.Focus();
    }

    private void Save_Click(object sender, RoutedEventArgs e)
    {
        var trigger     = TriggerBox.Text.Trim();
        var replacement = ReplacementBox.Text;
        if (string.IsNullOrEmpty(trigger))
        {
            MessageBox.Show("Enter the word to replace.", "AutoCorrect",
                MessageBoxButton.OK, MessageBoxImage.Information);
            TriggerBox.Focus();
            return;
        }

        // Rename: if a row was selected and its trigger differs, drop the old key.
        if (SelectedRow is { } row &&
            !string.Equals(row.Trigger, trigger, StringComparison.OrdinalIgnoreCase))
        {
            _db.DeleteAutocorrectRule(row.Trigger);
        }

        _db.SetAutocorrectRule(trigger, replacement);
        _manager.ReloadRules(_db);
        RefreshList();
        SelectByTrigger(trigger);
    }

    private void Delete_Click(object sender, RoutedEventArgs e)
    {
        if (SelectedRow is not { } row) return;
        if (MessageBox.Show($"Delete the rule '{row.Trigger}'?", "Confirm",
                MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;

        _db.DeleteAutocorrectRule(row.Trigger);
        _manager.ReloadRules(_db);
        RefreshList();
        TriggerBox.Clear();
        ReplacementBox.Clear();
        TriggerBox.Focus();
    }

    private void New_Click(object sender, RoutedEventArgs e)
    {
        RuleList.SelectedItem = null;
        DeleteBtn.IsEnabled   = false;
        TriggerBox.Clear();
        ReplacementBox.Clear();
        TriggerBox.Focus();
    }

    private void SelectByTrigger(string trigger)
    {
        for (int i = 0; i < RuleList.Items.Count; i++)
            if (string.Equals((RuleList.Items[i] as Row)?.Trigger, trigger, StringComparison.OrdinalIgnoreCase))
            {
                RuleList.SelectedIndex = i;
                RuleList.ScrollIntoView(RuleList.Items[i]);
                break;
            }
    }
}
