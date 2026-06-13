// Document comments — annotations attached to text ranges.
// Comments are stored at document level and reference a page index + block index + run range.

using System;
using System.Collections.Generic;

namespace ScanMaster.Core.Dom;

public record Comment
{
    public string   Id        { get; init; } = Guid.NewGuid().ToString("N")[..8];
    public string   Author    { get; init; } = Environment.UserName;
    public DateTime CreatedAt { get; init; } = DateTime.Now;
    public string   Text      { get; init; } = string.Empty;

    /// <summary>Page index (0-based) where the comment is anchored.</summary>
    public int PageIndex  { get; init; }

    /// <summary>Block index within the page.</summary>
    public int BlockIndex { get; init; }

    /// <summary>Character offset within the block text where the anchor starts.</summary>
    public int CharStart  { get; init; }

    /// <summary>Character offset where the anchor ends.</summary>
    public int CharEnd    { get; init; }

    /// <summary>Snippet of the text the comment is anchored to (for display).</summary>
    public string AnchorText { get; init; } = string.Empty;

    /// <summary>Whether this comment has been resolved.</summary>
    public bool Resolved { get; init; }
}

/// <summary>
/// Manages comments for a document. Stored alongside the Document DOM.
/// </summary>
public class CommentStore
{
    private readonly List<Comment> _comments = new();

    public IReadOnlyList<Comment> All => _comments;

    public int Count => _comments.Count;

    public void Add(Comment comment) => _comments.Add(comment);

    public void Remove(string id) => _comments.RemoveAll(c => c.Id == id);

    public void Resolve(string id)
    {
        var idx = _comments.FindIndex(c => c.Id == id);
        if (idx >= 0)
            _comments[idx] = _comments[idx] with { Resolved = true };
    }

    public void Update(string id, string newText)
    {
        var idx = _comments.FindIndex(c => c.Id == id);
        if (idx >= 0)
            _comments[idx] = _comments[idx] with { Text = newText };
    }

    public Comment? FindById(string id) => _comments.Find(c => c.Id == id);

    /// <summary>Get comments on a specific page, ordered by position.</summary>
    public IEnumerable<Comment> ForPage(int pageIndex) =>
        _comments.FindAll(c => c.PageIndex == pageIndex);

    /// <summary>Navigate: find the next comment after the given page/block position.</summary>
    public Comment? NextAfter(int pageIndex, int blockIndex)
    {
        return _comments
            .Where(c => !c.Resolved)
            .Where(c => c.PageIndex > pageIndex ||
                       (c.PageIndex == pageIndex && c.BlockIndex > blockIndex))
            .OrderBy(c => c.PageIndex)
            .ThenBy(c => c.BlockIndex)
            .FirstOrDefault()
            ?? _comments.Where(c => !c.Resolved)
               .OrderBy(c => c.PageIndex)
               .ThenBy(c => c.BlockIndex)
               .FirstOrDefault(); // Wrap around
    }

    /// <summary>Navigate: find the previous comment before the given position.</summary>
    public Comment? PrevBefore(int pageIndex, int blockIndex)
    {
        return _comments
            .Where(c => !c.Resolved)
            .Where(c => c.PageIndex < pageIndex ||
                       (c.PageIndex == pageIndex && c.BlockIndex < blockIndex))
            .OrderByDescending(c => c.PageIndex)
            .ThenByDescending(c => c.BlockIndex)
            .FirstOrDefault()
            ?? _comments.Where(c => !c.Resolved)
               .OrderByDescending(c => c.PageIndex)
               .ThenByDescending(c => c.BlockIndex)
               .FirstOrDefault(); // Wrap around
    }

    public void Clear() => _comments.Clear();
}
