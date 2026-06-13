// Custom AutomationPeer for a RichTextBox subclass that stores heading level
// as the HeadingLevelProperty attached property.
//
// NVDA and JAWS call GetHeadingLevelCore() as the caret moves, which lets
// them announce "heading level N" without requiring an RTF stylesheet.

using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;

namespace ScanMaster.Accessibility;

/// <summary>
/// Name of the attached DependencyProperty expected on each Paragraph
/// that carries a heading level (1–6; 0 = not a heading).
/// The property must be registered in the RichTextBox subclass.
/// </summary>
public interface IHeadingLevelHost
{
    int GetParagraphHeadingLevel();
}

/// <summary>
/// AutomationPeer for a RichTextBox that implements IHeadingLevelHost.
/// Exposes the heading level of the paragraph at the caret position via UIA.
/// </summary>
public class ScanMasterRichTextBoxAutomationPeer : RichTextBoxAutomationPeer
{
    public ScanMasterRichTextBoxAutomationPeer(RichTextBox owner)
        : base(owner) { }

    protected override AutomationHeadingLevel GetHeadingLevelCore()
    {
        if (Owner is IHeadingLevelHost host)
        {
            return host.GetParagraphHeadingLevel() switch
            {
                1 => AutomationHeadingLevel.Level1,
                2 => AutomationHeadingLevel.Level2,
                3 => AutomationHeadingLevel.Level3,
                4 => AutomationHeadingLevel.Level4,
                5 => AutomationHeadingLevel.Level5,
                6 => AutomationHeadingLevel.Level6,
                _ => AutomationHeadingLevel.None,
            };
        }
        return AutomationHeadingLevel.None;
    }
}
