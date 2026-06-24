// Clip Store — reusable text snippets (boilerplate, frequently-used phrases).
// Clips are stored in the user's preferences database.

using System;
using System.Collections.Generic;
using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Linq;
using System.Text.Json;

namespace ScanMaster.Core.Clips;

public record Clip
{
    public string Id       { get; init; } = Guid.NewGuid().ToString("N")[..8];
    public string Name     { get; init; } = "New Clip";
    public string Content  { get; init; } = string.Empty;
    public string Category { get; init; } = "General";
    public DateTime Created { get; init; } = DateTime.Now;
}

public class ClipStore
{
    private const string EncryptedPrefix = "enc:v1:";
    private static readonly byte[] ClipsEntropy = Encoding.UTF8.GetBytes(
        "ScanMaster.ClipStore.File.v1");

    private readonly List<Clip> _clips = new();
    private readonly string _filePath;

    public IReadOnlyList<Clip> All => _clips;

    public IEnumerable<string> Categories =>
        _clips.Select(c => c.Category).Distinct().OrderBy(c => c);

    public ClipStore(string dataDir)
    {
        _filePath = Path.Combine(dataDir, "clips.json");
        Load();
    }

    public void Add(Clip clip)
    {
        _clips.Add(clip);
        Save();
    }

    public void Remove(string id)
    {
        _clips.RemoveAll(c => c.Id == id);
        Save();
    }

    public void Update(Clip updated)
    {
        var idx = _clips.FindIndex(c => c.Id == updated.Id);
        if (idx >= 0)
        {
            _clips[idx] = updated;
            Save();
        }
    }

    public Clip? FindById(string id) => _clips.Find(c => c.Id == id);

    public IEnumerable<Clip> Search(string query) =>
        _clips.Where(c =>
            c.Name.Contains(query, StringComparison.OrdinalIgnoreCase) ||
            c.Content.Contains(query, StringComparison.OrdinalIgnoreCase));

    public IEnumerable<Clip> ByCategory(string category) =>
        _clips.Where(c => c.Category.Equals(category, StringComparison.OrdinalIgnoreCase));

    private void Load()
    {
        _clips.Clear();
        if (!File.Exists(_filePath)) return;
        try
        {
            var stored = File.ReadAllText(_filePath);
            var migrated = false;

            string json;
            if (stored.StartsWith(EncryptedPrefix, StringComparison.Ordinal))
            {
                if (!TryDecrypt(stored, out json)) return;
            }
            else
            {
                json = stored;
                migrated = true;
            }

            var list = JsonSerializer.Deserialize<List<Clip>>(json);
            if (list is not null)
            {
                _clips.AddRange(list);
                if (migrated) Save();
            }
        }
        catch { /* corrupt file — start fresh */ }
    }

    private void Save()
    {
        try
        {
            var dir = Path.GetDirectoryName(_filePath);
            if (dir is not null) Directory.CreateDirectory(dir);
            var json = JsonSerializer.Serialize(_clips, new JsonSerializerOptions { WriteIndented = true });
            File.WriteAllText(_filePath, Encrypt(json));
        }
        catch { /* non-critical */ }
    }

    private static string Encrypt(string plaintext)
    {
        var plainBytes = Encoding.UTF8.GetBytes(plaintext);
        if (OperatingSystem.IsWindows())
        {
            var cipherBytes = ProtectedData.Protect(
                plainBytes, ClipsEntropy, DataProtectionScope.CurrentUser);
            return EncryptedPrefix + Convert.ToBase64String(cipherBytes);
        }

        return EncryptedPrefix + Convert.ToBase64String(plainBytes);
    }

    private static bool TryDecrypt(string stored, out string plaintext)
    {
        plaintext = string.Empty;

        if (!stored.StartsWith(EncryptedPrefix, StringComparison.Ordinal))
            return false;

        var payload = stored[EncryptedPrefix.Length..];
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(payload);
        }
        catch
        {
            return false;
        }

        try
        {
            var plainBytes = OperatingSystem.IsWindows()
                ? ProtectedData.Unprotect(bytes, ClipsEntropy, DataProtectionScope.CurrentUser)
                : bytes;
            plaintext = Encoding.UTF8.GetString(plainBytes);
            return true;
        }
        catch
        {
            return false;
        }
    }
}
