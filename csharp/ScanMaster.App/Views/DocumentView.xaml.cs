using System.Windows;
using System.Windows.Controls;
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
    private bool          _showText = true;

    public DocumentModel Model => _model;
    public ScanMasterRichTextBox Editor => DocEditor;
    public int CurrentPageIndex => _currentPageIndex;

    public DocumentView(DocumentModel model)
    {
        InitializeComponent();
        _model = model;
        DocEditor.SetDocumentStyles(Application.Current.Resources.MergedDictionaries[0]);
        LoadCurrentPage();
    }

    // -----------------------------------------------------------------
    // Page navigation
    // -----------------------------------------------------------------

    public void NavigateToPage(int pageIndex)
    {
        SaveCurrentPage();
        _currentPageIndex = pageIndex;
        LoadCurrentPage();
    }

    public void LoadCurrentPage()
    {
        if (_model.Dom.Pages.Count == 0) return;
        var page = _model.Dom.Pages[_currentPageIndex];
        DocEditor.LoadPage(page, _model.Dom.Styles);
        LoadPageImage(page);
    }

    private void SaveCurrentPage()
    {
        if (_model.Dom.Pages.Count == 0) return;
        var extractedPage = DocEditor.ExtractPage(_currentPageIndex + 1);

        // Replace the page in the DOM
        var pages = new System.Collections.Generic.List<DomPage>(_model.Dom.Pages)
        {
            [_currentPageIndex] = extractedPage
        };
        var updated = _model.Dom with { Pages = pages };
        _model.ReplaceDocument(updated);
        _model.MarkDirty();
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

        using var ms = new System.IO.MemoryStream(bytes);
        var bitmap = new BitmapImage();
        bitmap.BeginInit();
        bitmap.StreamSource = ms;
        bitmap.CacheOption  = BitmapCacheOption.OnLoad;
        bitmap.EndInit();
        PageImage.Source = bitmap;
    }

    public void SetViewMode(ViewMode mode)
    {
        _showImage = mode is ViewMode.Image or ViewMode.Both;
        _showText  = mode is ViewMode.Text  or ViewMode.Both;

        ImageCol.Width   = _showImage ? new GridLength(350) : new GridLength(0);
        Splitter.Visibility = _showImage && _showText ? Visibility.Visible : Visibility.Collapsed;
        DocEditor.Visibility = _showText ? Visibility.Visible : Visibility.Collapsed;
    }
}

public enum ViewMode { Text, Image, Both }
