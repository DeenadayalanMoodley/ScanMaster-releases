using System;
using System.IO;
using System.Linq;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Tests;

public class SpeechPreferencesRegressionTests
{
    [Fact]
    public void UpsertSpeechProfile_WithActiveFlag_SwitchesActiveProfile()
    {
        var dbPath = Path.Combine(Path.GetTempPath(), $"sm_speech_{Guid.NewGuid():N}.db");
        try
        {
            using var db = new PreferencesDb(dbPath);

            db.UpsertSpeechProfile(new SpeechProfile(
                Id: 0,
                Name: "Default",
                Engine: "sapi5",
                Voice: "VoiceA",
                Rate: 0,
                Volume: 100,
                IsActive: true));

            db.UpsertSpeechProfile(new SpeechProfile(
                Id: 0,
                Name: "BookReading",
                Engine: "sapi5",
                Voice: "VoiceB",
                Rate: 2,
                Volume: 90,
                IsActive: true));

            var active = db.GetActiveSpeechProfile();
            Assert.NotNull(active);
            Assert.Equal("BookReading", active!.Name);
            Assert.True(active.IsActive);

            var profiles = db.GetSpeechProfiles();
            Assert.Equal(2, profiles.Count);
            Assert.Single(profiles.Where(p => p.IsActive));
        }
        finally
        {
            try
            {
                if (File.Exists(dbPath)) File.Delete(dbPath);
            }
            catch
            {
                // Best-effort cleanup for Windows file-lock timing in tests.
            }
        }
    }

    [Fact]
    public void SpeechRateKeys_CanBeRoundTrippedWithSapiCompatibility()
    {
        var dbPath = Path.Combine(Path.GetTempPath(), $"sm_speech_{Guid.NewGuid():N}.db");
        try
        {
            using var db = new PreferencesDb(dbPath);

            db.SetSetting("prefs.speech_engine", "sapi5");
            db.SetSetting("prefs.speech_sapi_rate", 6);
            db.SetSetting("prefs.speech_rate", SapiRateToWpm(6));

            var sapiRate = db.GetSettingInt("prefs.speech_sapi_rate", 0);
            var wpmRate = db.GetSettingInt("prefs.speech_rate", 200);

            Assert.Equal(6, sapiRate);
            Assert.Equal(SapiRateToWpm(6), wpmRate);
            Assert.Equal(6, WpmToSapiRate(wpmRate));
        }
        finally
        {
            try
            {
                if (File.Exists(dbPath)) File.Delete(dbPath);
            }
            catch
            {
                // Best-effort cleanup for Windows file-lock timing in tests.
            }
        }
    }

    private static int SapiRateToWpm(int sapiRate)
        => (int)((Math.Clamp(sapiRate, -10, 10) + 10) / 20.0 * 350 + 50);

    private static int WpmToSapiRate(int wpm)
    {
        int clamped = Math.Clamp(wpm, 50, 400);
        return Math.Clamp((int)Math.Round((clamped - 50) / 350.0 * 20.0 - 10.0), -10, 10);
    }
}
