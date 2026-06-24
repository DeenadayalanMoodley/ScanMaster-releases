using System;
using System.IO;
using System.Linq;
using ScanMaster.Core.Clips;

namespace ScanMaster.Tests;

public class ClipStoreSecurityTests
{
    [Fact]
    public void Save_WritesEncryptedFile_AndRoundTrips()
    {
        var dir = Path.Combine(Path.GetTempPath(), $"sm_clips_{Guid.NewGuid():N}");
        try
        {
            var store = new ClipStore(dir);
            store.Add(new Clip
            {
                Name = "Secret",
                Content = "Sensitive clip body",
                Category = "Test"
            });

            var filePath = Path.Combine(dir, "clips.json");
            Assert.True(File.Exists(filePath));

            var raw = File.ReadAllText(filePath);
            Assert.StartsWith("enc:v1:", raw, StringComparison.Ordinal);
            Assert.DoesNotContain("Sensitive clip body", raw, StringComparison.Ordinal);

            var reloaded = new ClipStore(dir);
            var clip = reloaded.All.Single();
            Assert.Equal("Secret", clip.Name);
            Assert.Equal("Sensitive clip body", clip.Content);
        }
        finally
        {
            try
            {
                if (Directory.Exists(dir)) Directory.Delete(dir, recursive: true);
            }
            catch
            {
                // Best-effort test cleanup.
            }
        }
    }

    [Fact]
    public void Load_LegacyPlaintextFile_MigratesToEncrypted()
    {
        var dir = Path.Combine(Path.GetTempPath(), $"sm_clips_{Guid.NewGuid():N}");
        try
        {
            Directory.CreateDirectory(dir);
            var filePath = Path.Combine(dir, "clips.json");
            File.WriteAllText(filePath,
                "[{\"Id\":\"abc12345\",\"Name\":\"Legacy\",\"Content\":\"Legacy plaintext clip\",\"Category\":\"General\",\"Created\":\"2026-01-01T00:00:00\"}]");

            var store = new ClipStore(dir);
            Assert.Single(store.All);
            Assert.Equal("Legacy plaintext clip", store.All[0].Content);

            var raw = File.ReadAllText(filePath);
            Assert.StartsWith("enc:v1:", raw, StringComparison.Ordinal);
            Assert.DoesNotContain("Legacy plaintext clip", raw, StringComparison.Ordinal);
        }
        finally
        {
            try
            {
                if (Directory.Exists(dir)) Directory.Delete(dir, recursive: true);
            }
            catch
            {
                // Best-effort test cleanup.
            }
        }
    }
}
