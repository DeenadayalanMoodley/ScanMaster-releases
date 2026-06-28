using System;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Xps.Packaging;
using System.Windows.Xps;
using ScanMaster.Core.Dom;
using ScanMaster.App.Printing;

namespace ScanMaster.App.Dialogs;

public partial class PrintPreviewDialog : Window
{
    private readonly Document _doc;
    private readonly string   _title;
    private readonly ResourceDictionary? _styles;
    private XpsDocument? _xpsDoc;
    private string? _xpsPath;

    public PrintPreviewDialog(Document doc, string title, ResourceDictionary? styles = null)
    {
        _doc    = doc;
        _title  = title;
        _styles = styles;
        InitializeComponent();
        HelpDialog.BindF1(this, "saving_documents");
        Loaded  += OnLoaded;
        Closed  += OnClosed;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        try { LoadPreview(); }
        catch (Exception ex)
        {
            MessageBox.Show($"Preview error: {ex.Message}", "Print Preview",
                MessageBoxButton.OK, MessageBoxImage.Warning);
        }
        // Focus the Print button on open — it's the primary action of this
        // dialog and lets keyboard users hit Enter immediately. Dispatched at
        // Input priority so WPF finishes its own focus-cycle first.
        Dispatcher.BeginInvoke(new Action(() => PrintButton.Focus()),
            System.Windows.Threading.DispatcherPriority.Input);
    }

    private void LoadPreview()
    {
        // Build a FlowDocument, paginate it to XPS, then show in DocumentViewer
        var fd = DocumentPrinter.BuildFlowDocument(_doc, _styles);
        fd.PageWidth   = 816;   // Letter width at 96 dpi
        fd.PageHeight  = 1056;  // Letter height at 96 dpi
        fd.PagePadding = new Thickness(96);
        fd.ColumnWidth = double.PositiveInfinity;

        // Write to temp XPS file
        _xpsPath = Path.GetTempFileName() + ".xps";
        using (_xpsDoc = new XpsDocument(_xpsPath, System.IO.FileAccess.ReadWrite))
        {
            var xpsWriter = XpsDocument.CreateXpsDocumentWriter(_xpsDoc);
            xpsWriter.Write(((IDocumentPaginatorSource)fd).DocumentPaginator);
        }

        // Reload for display
        _xpsDoc = new XpsDocument(_xpsPath, System.IO.FileAccess.Read);
        var seq = _xpsDoc.GetFixedDocumentSequence();
        Viewer.Document = seq;
        UpdatePageLabel();
    }

    private void UpdatePageLabel()
    {
        if (Viewer.Document is System.Windows.Documents.FixedDocumentSequence seq)
            PageLabel.Text = $"Page {Viewer.MasterPageNumber} of {seq.DocumentPaginator.PageCount}";
    }

    private void Print_Click(object sender, RoutedEventArgs e)
    {
        DocumentPrinter.Print(_doc, _title, _styles);
    }

    private void Prev_Click(object sender, RoutedEventArgs e)
    {
        if (Viewer.MasterPageNumber > 1)
        {
            Viewer.PreviousPage();
            UpdatePageLabel();
        }
    }

    private void Next_Click(object sender, RoutedEventArgs e)
    {
        Viewer.NextPage();
        UpdatePageLabel();
    }

    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    private void OnClosed(object? sender, EventArgs e)
    {
        _xpsDoc?.Close();
        if (_xpsPath is not null && File.Exists(_xpsPath))
            try { File.Delete(_xpsPath); } catch { }
    }
}
