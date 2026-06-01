using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using ScanMaster.App.Editor;
using ScanMaster.Core;
using ScanMaster.Core.Dom;
using DomPage = ScanMaster.Core.Dom.Page;

namespace ScanMaster.App.Views;

public partial class DocumentView : UserControl
{
    private DocumentModel _model;
    private int           _currentPageIndex = 0;
    private bool          _showImage;
    private bool          _showText  = true;
    private bool          _continuous = true;

    public DocumentModel Model            => _model;
    public ScanMasterRichTextBox Editor   => DocEditor;
    public int CurrentPageIndex           => _currentPageIndex;
    public bool IsContinuous              => _continuous;

    public void SetContinuous(bool continuous)
    {
        if (_continuous == continuous) return;
        _continuous = continuous;
        LoadCurrentPage();
    }

    // -----------------------------------------------------------------
    // Document-position slider
    // In continuous mode the slider moves the insertion point (caret)
    // through the document by character offset without stealing focus.
    // In single-page mode it falls back to page navigation.
    // -----------------------------------------------------------------

    public void UpdateSlider()
    {
        _suppressSliderEvent = true;
        try
        {
            if (_continuous)
            {
                var doc   = DocEditor.Document;
                int total = doc.ContentStart.GetOffsetToPosition(doc.ContentEnd);
                int cur   = 0;
                try { cur = doc.ContentStart.GetOffsetToPosition(DocEditor.CaretPosition); }
                catch { /* caret may be invalid during load */ }

                PageSlider.Maximum   = Math.Max(1, total);
                PageSlider.IsEnabled = total > 0;
                PageSlider.Value     = Math.Max(0, Math.Min(cur, total));
                PageSlider.SmallChange = 1;
                PageSlider.LargeChange = Math.Max(1, total / 20); // ~5% jump per Page key

                // Update the accessible name so NVDA reads position when slider is focused.
                System.Windows.Automation.AutomationProperties.SetName(
                    PageSlider, $"Document position, character {Math.Max(0, cur)} of {total}");
            }
            else
            {
                int count = _model.Dom.Pages.Count;
                PageSlider.Maximum   = Math.Max(0, count - 1);
                PageSlider.IsEnabled = count > 1;
                PageSlider.Value     = _currentPageIndex;
                PageSlider.SmallChange = 1;
                PageSlider.LargeChange = 1;
            }
        }
        finally
        {
            _suppressSliderEvent = false;
        }
    }

    private bool _suppressSliderEvent;

    private void PageSlider_ValueChanged(object sender, System.Windows.RoutedPropertyChangedEventArgs<double> e)
    {
        if (_suppressSliderEvent) return;

        if (_continuous)
        {
            // Move the insertion point without focusing the editor.
            int offset = (int)Math.Round(e.NewValue);
            var doc = DocEditor.Document;
            var pos = doc.ContentStart.GetPositionAtOffset(offset, LogicalDirection.Forward);
            if (pos is null) return;

            // Set caret — this does NOT steal focus from the slider.
            DocEditor.CaretPosition = pos;

            // Scroll so the new position is visible without focusing the editor.
            pos.Paragraph?.BringIntoView();
        }
        else
        {
            int target = (int)Math.Round(e.NewValue);
            if (target != _currentPageIndex)
                NavigateToPage(target);
        }
    }

    public DocumentView(DocumentModel model)
    {
        InitializeComponent();
        _model = model;
        DocEditor.SetDocumentStyles(Application.Current.Resources.MergedDictionaries[0]);

        // Keep the position slider in sync with the caret as the user navigates.
        // Background priority so rapid keystrokes don't freeze the UI.
        DocEditor.SelectionChanged += (_, _) =>
            Dispatcher.InvokeAsync(UpdateSlider,
                System.Windows.Threading.DispatcherPriority.Background);

        LoadCurrentPage();
    }

    // -----------------------------------------------------------------
    // Page navigation
    // -----------------------------------------------------------------

    public void NavigateToPage(int pageIndex)
    {
        if (_continuous)
        {
            ScrollToPageInContinuousView(pageIndex);
            _currentPageIndex = pageIndex;
        }
        else
        {
            SaveCurrentPage();
            _currentPageIndex = pageIndex;
            LoadCurrentPage();
            // Move keyboard focus to the editor after loading the new page so
            // NVDA/JAWS immediately reads the page content without the user
            // having to Tab or click into the editor manually.
            DocEditor.Focus();
        }
        UpdateSlider();
    }

    public void LoadCurrentPage()
    {
        if (_continuous)   { LoadContinuousView(); return; }
        if (_model.Dom.Pages.Count == 0) return;
        var page = _model.Dom.Pages[_currentPageIndex];
        DocEditor.LoadPage(page, _model.Dom.Styles);
        LoadPageImage(page);
    }

    /// <summary>
    /// Incrementally appends one page's content to the current view without
    /// rebuilding the entire FlowDocument.  Used by the streaming OCR import.
    /// </summary>
    public void AppendPageToView(DomPage page)
    {
        if (!_continuous)
            return; // Single-page view: user navigates manually; nothing to do here.

        var fd = DocEditor.Document;

        // Page separator (same style as LoadContinuousView)
        if (fd.Blocks.Count > 0)
        {
            fd.Blocks.Add(new Paragraph
            {
                Background  = Brushes.Gray,
                Margin      = new Thickness(0, 8, 0, 8),
                Padding     = new Thickness(0, 2, 0, 2),
            });
        }

        foreach (var block in page.Blocks)
        {
            var para = BuildFlowParagraph(block);
            if (para is not null)
                fd.Blocks.Add(para);
        }
    }

    public void SaveCurrentPage()
    {
        if (_continuous) { SaveContinuousView(); return; }
        if (_model.Dom.Pages.Count == 0) return;
        var extractedPage = DocEditor.ExtractPage(_currentPageIndex + 1);
        var pages = new List<DomPage>(_model.Dom.Pages) { [_currentPageIndex] = extractedPage };
        _model.ReplaceDocument(_model.Dom with { Pages = pages });
        _model.MarkDirty();
    }

    // -----------------------------------------------------------------
    // Continuous view
    // -----------------------------------------------------------------

    private void LoadContinuousView()
    {
        // Build one FlowDocument with all pages; page breaks between them
        var fd = new FlowDocument
        {
            FontFamily  = new FontFamily("Times New Roman"),
            FontSize    = 12,
        };

        bool first = true;
        foreach (var page in _model.Dom.Pages)
        {
            if (!first)
            {
                // Visual page separator
                var sep = new Paragraph
                {
                    Background       = Brushes.Gray,
                    Margin           = new Thickness(0, 8, 0, 8),
                    // height via padding
                    Padding          = new Thickness(0, 2, 0, 2),
                    BreakPageBefore  = false,
                };
                fd.Blocks.Add(sep);
            }
            first = false;

            foreach (var block in page.Blocks)
            {
                var para = BuildFlowParagraph(block);
                if (para is not null) fd.Blocks.Add(para);
            }

        }

        DocEditor.Document = fd;
        // Place caret at first real text position (inside the first Run),
        // not at ContentStart which is before the first Paragraph tag.
        var firstTextPos = DocEditor.Document.ContentStart
            .GetInsertionPosition(LogicalDirection.Forward);
        if (firstTextPos is not null)
            DocEditor.CaretPosition = firstTextPos;
    }

    private System.Windows.Documents.Block? BuildFlowParagraph(Core.Dom.Block b)
    {
        // Mirror ScanMasterRichTextBox.LoadPage but inline here for continuous view.
        switch (b.BlockKind)
        {
            case BlockType.Paragraph:
            case BlockType.Heading:
            case BlockType.Quote:
            case BlockType.Code:
            {
                var para      = new Paragraph();
                var styleName = b.BlockKind == BlockType.Heading
                    ? $"Heading {b.Level}" : b.Style;

                // Apply the named WPF paragraph style (font size, weight, etc.)
                var res = Application.Current.TryFindResource(styleName);
                if (res is System.Windows.Style st) para.Style = st;

                // Tag the paragraph so the automation peer can report heading level
                // to NVDA/JAWS (UIA StyleId) and so style extraction round-trips.
                if (b.BlockKind == BlockType.Heading)
                    para.SetValue(ScanMasterRichTextBox.HeadingLevelProperty, b.Level);
                para.SetValue(ScanMasterRichTextBox.StyleNameProperty, styleName);

                para.TextAlignment = b.Alignment switch
                {
                    "center"  => TextAlignment.Center,
                    "right"   => TextAlignment.Right,
                    "justify" => TextAlignment.Justify,
                    _         => TextAlignment.Left,
                };

                foreach (var run in b.Runs)
                {
                    var wr = new System.Windows.Documents.Run(run.Text);
                    if (run.Bold)   wr.FontWeight = FontWeights.Bold;
                    if (run.Italic) wr.FontStyle  = FontStyles.Italic;
                    para.Inlines.Add(wr);
                }
                return para;
            }
            default:
                return null;
        }
    }

    private void SaveContinuousView()
    {
        // In continuous view we don't extract per-page — too complex for now.
        // Mark dirty so the user knows to save explicitly.
        _model.MarkDirty();
    }

    private void ScrollToPageInContinuousView(int pageIndex)
    {
        // Jump to page separator block at index pageIndex
        int blockIdx = 0;
        int separatorCount = 0;
        foreach (System.Windows.Documents.Block fb in DocEditor.Document.Blocks)
        {
            if (fb is Paragraph p && p.Background == Brushes.Gray)
            {
                separatorCount++;
                if (separatorCount == pageIndex)
                {
                    p.BringIntoView();
                    return;
                }
            }
        }
    }

    // -----------------------------------------------------------------
    // Image panel
    // -----------------------------------------------------------------

    private void LoadPageImage(DomPage page)
    {
        if (page.ImagePath is null || _model.Dom.ImageData is null ||
            !_model.Dom.ImageData.TryGetValue(page.ImagePath, out var bytes))
        {
            PageImage.Source = null;
            return;
        }
        PageImage.Source = LoadBitmapFromBytes(bytes);
    }

    // -----------------------------------------------------------------
    // View mode
    // -----------------------------------------------------------------

    public void SetViewMode(ViewMode mode)
    {
        _showImage  = mode is ViewMode.Image or ViewMode.Both;
        _showText   = mode is ViewMode.Text  or ViewMode.Both or ViewMode.Continuous;
        _continuous = mode == ViewMode.Continuous;

        DocGrid.ColumnDefinitions[0].Width = _showImage ? new GridLength(350) : new GridLength(0);
        ImageSplitter.Visibility = _showImage && _showText ? Visibility.Visible : Visibility.Collapsed;
        DocEditor.Visibility = _showText ? Visibility.Visible : Visibility.Collapsed;

        LoadCurrentPage();
    }

    // -----------------------------------------------------------------
    // Page thumbnails (RenderTargetBitmap)
    // -----------------------------------------------------------------

    /// <summary>
    /// Renders the current page content to a 120×160 thumbnail bitmap.
    /// Call this after LoadCurrentPage() while the editor is visible.
    /// </summary>
    public BitmapSource? RenderThumbnail(int width = 120, int height = 160)
    {
        if (!IsLoaded || !IsVisible) return null;
        try
        {
            // Scale editor content to thumbnail size
            double scaleX = width  / ActualWidth;
            double scaleY = height / ActualHeight;
            double scale  = Math.Min(scaleX, scaleY);

            var rtb = new RenderTargetBitmap(
                (int)(ActualWidth * scale),
                (int)(ActualHeight * scale),
                96 * scale, 96 * scale,
                PixelFormats.Pbgra32);

            var transform = new ScaleTransform(scale, scale);
            var drawingVisual = new DrawingVisual();
            using (var dc = drawingVisual.RenderOpen())
            {
                var vb = new VisualBrush(DocEditor)
                {
                    Stretch = Stretch.None,
                    AlignmentX = AlignmentX.Left,
                    AlignmentY = AlignmentY.Top,
                };
                dc.DrawRectangle(vb, null,
                    new Rect(0, 0, ActualWidth * scale, ActualHeight * scale));
            }
            rtb.Render(drawingVisual);
            rtb.Freeze();
            return rtb;
        }
        catch { return null; }
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static BitmapImage LoadBitmapFromBytes(byte[] bytes)
    {
        using var ms = new MemoryStream(bytes);
        var bmp = new BitmapImage();
        bmp.BeginInit();
        bmp.StreamSource = ms;
        bmp.CacheOption  = BitmapCacheOption.OnLoad;
        bmp.EndInit();
        bmp.Freeze();
        return bmp;
    }
}

public enum ViewMode { Text, Image, Both, Continuous }
