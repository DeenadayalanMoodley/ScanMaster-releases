using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using ScanMaster.App.Editor;
using ScanMaster.Core.Dom;

// Alias DOM types that clash with WPF types
using DomBlock = ScanMaster.Core.Dom.Block;
using DomPage  = ScanMaster.Core.Dom.Page;
using DomRun   = ScanMaster.Core.Dom.Run;

namespace ScanMaster.App;

public partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();
        DocEditor.SetDocumentStyles(Application.Current.Resources.MergedDictionaries[0]);
        LoadSampleDocument();
    }

    private void LoadSampleDocument()
    {
        var page = new DomPage
        {
            Number = 1,
            Blocks = new()
            {
                new DomBlock
                {
                    BlockKind = BlockType.Heading,
                    Level = 1,
                    Style = "Heading 1",
                    Runs  = new() { new DomRun { Text = "Welcome to ScanMaster" } },
                },
                new DomBlock
                {
                    BlockKind = BlockType.Heading,
                    Level = 2,
                    Style = "Heading 2",
                    Runs  = new() { new DomRun { Text = "Getting Started" } },
                },
                new DomBlock
                {
                    BlockKind = BlockType.Paragraph,
                    Style = "Normal",
                    Runs  = new()
                    {
                        new DomRun { Text = "This is a " },
                        new DomRun { Text = "bold",   Bold = true },
                        new DomRun { Text = " and " },
                        new DomRun { Text = "italic", Italic = true },
                        new DomRun { Text = " document." },
                    },
                },
                new DomBlock
                {
                    BlockKind = BlockType.Quote,
                    Style = "Quote",
                    Runs  = new() { new DomRun { Text = "Accessibility is not a feature, it is a social trend." } },
                },
                new DomBlock
                {
                    BlockKind = BlockType.Code,
                    Style = "Code",
                    Runs  = new() { new DomRun { Text = "Console.WriteLine(\"Hello, World!\");" } },
                },
            },
        };

        DocEditor.LoadPage(page, BuiltinStyles.CreateDefault());
        DocEditor.Focus();
    }

    private void StyleCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (StyleCombo.SelectedItem is ComboBoxItem item &&
            item.Content is string styleName &&
            DocEditor.CaretPosition?.Paragraph is Paragraph para)
        {
            var wpfStyle = TryFindResource(styleName) as System.Windows.Style;
            if (wpfStyle is not null) para.Style = wpfStyle;
        }
    }

    private void DocEditor_SelectionChanged(object sender, RoutedEventArgs e)
    {
        var para = DocEditor.CaretPosition?.Paragraph;
        if (para is null) return;

        var styleName = para.GetValue(ScanMasterRichTextBox.StyleNameProperty) as string ?? "Normal";
        StatusText.Text = styleName;

        for (int i = 0; i < StyleCombo.Items.Count; i++)
        {
            if (StyleCombo.Items[i] is ComboBoxItem ci && ci.Content as string == styleName)
            {
                StyleCombo.SelectedIndex = i;
                break;
            }
        }
    }
}
