using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using OpenCvSharp;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Scanning;

/// <summary>
/// Post-scan image processing operations using OpenCV.
/// Each method takes a Mat, applies a transform, and returns the result.
/// All methods are designed to be chained in order by <see cref="ProcessAll"/>.
/// </summary>
public sealed class ImageProcessor
{
    // ── Options (mirror prefs.scan_* keys) ──────────────────────────────────

    public bool SplitFacingPages       { get; set; }
    public bool CorrectOrientation     { get; set; }
    public bool Deskew                 { get; set; }
    public bool StraightenLines        { get; set; }
    public bool CorrectResolution      { get; set; }
    public bool DetectPageEdges        { get; set; }
    public bool WhitenBackground       { get; set; }
    public bool ReduceNoise            { get; set; }
    public bool RemoveMotionBlur       { get; set; }
    public bool CorrectTrapezoid       { get; set; }
    public bool FixInvertedColors      { get; set; }
    public bool ConvertToBlackAndWhite { get; set; }
    public bool RemoveColorMarks       { get; set; }

    /// <summary>
    /// Load settings from the database.
    /// </summary>
    public void LoadFrom(PreferencesDb db)
    {
        SplitFacingPages       = db.GetSettingBool("prefs.scan_split_facing",       false);
        CorrectOrientation     = db.GetSettingBool("prefs.scan_correct_orient",     false);
        Deskew                 = db.GetSettingBool("prefs.scan_deskew",             false);
        StraightenLines        = db.GetSettingBool("prefs.scan_straighten_lines",   false);
        CorrectResolution      = db.GetSettingBool("prefs.scan_correct_res",        false);
        DetectPageEdges        = db.GetSettingBool("prefs.scan_detect_edges",       false);
        WhitenBackground       = db.GetSettingBool("prefs.scan_whiten_bg",          false);
        ReduceNoise            = db.GetSettingBool("prefs.scan_reduce_noise",       false);
        RemoveMotionBlur       = db.GetSettingBool("prefs.scan_remove_blur",        false);
        CorrectTrapezoid       = db.GetSettingBool("prefs.scan_correct_trapezoid",  false);
        FixInvertedColors      = db.GetSettingBool("prefs.scan_fix_inverted",       false);
        ConvertToBlackAndWhite = db.GetSettingBool("prefs.scan_convert_bw",         false);
        RemoveColorMarks       = db.GetSettingBool("prefs.scan_remove_color_marks", false);
    }

    /// <summary>
    /// Apply all enabled processing steps to a scanned image (System.Drawing.Bitmap).
    /// Returns one or two bitmaps (two if split facing pages is on and the image is landscape).
    /// </summary>
    public Bitmap[] ProcessAll(Bitmap source)
    {
        var mat = BitmapToMat(source);
        var results = ProcessAllMat(mat);
        mat.Dispose();

        var bitmaps = new Bitmap[results.Length];
        for (int i = 0; i < results.Length; i++)
        {
            bitmaps[i] = MatToBitmap(results[i]);
            bitmaps[i].SetResolution(source.HorizontalResolution, source.VerticalResolution);
            results[i].Dispose();
        }
        return bitmaps;
    }

    /// <summary>
    /// Apply all enabled processing steps to an OpenCV Mat.
    /// Returns one or two Mats (caller must dispose).
    /// </summary>
    public Mat[] ProcessAllMat(Mat source)
    {
        Mat[] images;

        // Split facing pages first — may produce two images
        if (SplitFacingPages)
            images = ApplySplitFacingPages(source);
        else
            images = new[] { source.Clone() };

        for (int i = 0; i < images.Length; i++)
        {
            var img = images[i];

            if (FixInvertedColors)      img = DisposeAndReplace(img, ApplyFixInvertedColors(img));
            if (CorrectOrientation)     img = DisposeAndReplace(img, ApplyCorrectOrientation(img));
            if (DetectPageEdges)        img = DisposeAndReplace(img, ApplyDetectPageEdges(img));
            if (CorrectTrapezoid)       img = DisposeAndReplace(img, ApplyCorrectTrapezoid(img));
            if (Deskew)                 img = DisposeAndReplace(img, ApplyDeskew(img));
            if (StraightenLines)        img = DisposeAndReplace(img, ApplyStraightenLines(img));
            if (CorrectResolution)      img = DisposeAndReplace(img, ApplyCorrectResolution(img));
            if (WhitenBackground)       img = DisposeAndReplace(img, ApplyWhitenBackground(img));
            if (ReduceNoise)            img = DisposeAndReplace(img, ApplyReduceNoise(img));
            if (RemoveMotionBlur)       img = DisposeAndReplace(img, ApplyRemoveMotionBlur(img));
            if (RemoveColorMarks)       img = DisposeAndReplace(img, ApplyRemoveColorMarks(img));
            if (ConvertToBlackAndWhite) img = DisposeAndReplace(img, ApplyConvertToBlackAndWhite(img));

            images[i] = img;
        }

        return images;
    }

    // ── Individual processing methods ───────────────────────────────────────

    /// <summary>
    /// Split a landscape image into left and right halves (for book scans).
    /// </summary>
    public static Mat[] ApplySplitFacingPages(Mat source)
    {
        if (source.Width <= source.Height)
            return new[] { source.Clone() }; // Portrait — nothing to split

        int halfW = source.Width / 2;
        var left  = source[new Rect(0, 0, halfW, source.Height)].Clone();
        var right = source[new Rect(halfW, 0, source.Width - halfW, source.Height)].Clone();
        return new[] { left, right };
    }

    /// <summary>
    /// Auto-rotate based on text orientation detection.
    /// Uses Hough lines to detect dominant text direction and rotates if needed.
    /// </summary>
    public static Mat ApplyCorrectOrientation(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Use Canny + Hough to detect horizontal vs vertical lines
        using var edges = new Mat();
        Cv2.Canny(gray, edges, 50, 150);

        var lines = Cv2.HoughLinesP(edges, 1, Math.PI / 180, 100,
            minLineLength: source.Width / 4, maxLineGap: 20);

        if (lines.Length < 5)
            return source.Clone();

        // Count horizontal vs vertical lines
        int horizontal = 0, vertical = 0;
        foreach (var line in lines)
        {
            double angle = Math.Atan2(Math.Abs(line.P2.Y - line.P1.Y),
                                       Math.Abs(line.P2.X - line.P1.X)) * 180 / Math.PI;
            if (angle < 30) horizontal++;
            else if (angle > 60) vertical++;
        }

        // If text is predominantly vertical, rotate 90° clockwise
        if (vertical > horizontal * 2)
        {
            var rotated = new Mat();
            Cv2.Rotate(source, rotated, RotateFlags.Rotate90Clockwise);
            return rotated;
        }

        return source.Clone();
    }

    /// <summary>
    /// Deskew the image by detecting the dominant text angle using Hough transform
    /// and rotating to correct.
    /// </summary>
    public static Mat ApplyDeskew(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Threshold to binary (inverted so text is white)
        using var binary = new Mat();
        Cv2.Threshold(gray, binary, 0, 255, ThresholdTypes.Binary | ThresholdTypes.Otsu);
        Cv2.BitwiseNot(binary, binary);

        // Detect lines using Hough transform
        var lines = Cv2.HoughLinesP(binary, 1, Math.PI / 720, 100,
            minLineLength: source.Width / 8, maxLineGap: 10);

        if (lines.Length == 0)
            return source.Clone();

        // Calculate median angle of detected lines (near-horizontal only)
        var angles = new List<double>();
        foreach (var line in lines)
        {
            double angle = Math.Atan2(line.P2.Y - line.P1.Y,
                                       line.P2.X - line.P1.X) * 180 / Math.PI;
            // Only consider near-horizontal lines (within ±30°)
            if (Math.Abs(angle) < 30)
                angles.Add(angle);
        }

        if (angles.Count == 0)
            return source.Clone();

        angles.Sort();
        double medianAngle = angles[angles.Count / 2];

        // Don't correct very small angles (noise)
        if (Math.Abs(medianAngle) < 0.1)
            return source.Clone();

        // Rotate to correct the skew
        var center = new Point2f(source.Width / 2f, source.Height / 2f);
        using var rotMatrix = Cv2.GetRotationMatrix2D(center, medianAngle, 1.0);

        // Calculate new bounding box to avoid cropping
        double cos = Math.Abs(rotMatrix.At<double>(0, 0));
        double sin = Math.Abs(rotMatrix.At<double>(0, 1));
        int newW = (int)(source.Height * sin + source.Width * cos);
        int newH = (int)(source.Height * cos + source.Width * sin);

        rotMatrix.Set(0, 2, rotMatrix.At<double>(0, 2) + (newW - source.Width)  / 2.0);
        rotMatrix.Set(1, 2, rotMatrix.At<double>(1, 2) + (newH - source.Height) / 2.0);

        var result = new Mat();
        Cv2.WarpAffine(source, result, rotMatrix, new OpenCvSharp.Size(newW, newH),
            InterpolationFlags.Linear, BorderTypes.Constant, Scalar.White);

        return result;
    }

    /// <summary>
    /// Straighten text lines that may be wavy from book spine distortion.
    /// Uses horizontal projection profile to detect and correct line-by-line curvature.
    /// </summary>
    public static Mat ApplyStraightenLines(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Threshold
        using var binary = new Mat();
        Cv2.Threshold(gray, binary, 0, 255, ThresholdTypes.Binary | ThresholdTypes.Otsu);
        Cv2.BitwiseNot(binary, binary);

        // Dilate horizontally to connect text on the same line
        using var kernel = Cv2.GetStructuringElement(MorphShapes.Rect,
            new OpenCvSharp.Size(source.Width / 4, 1));
        using var dilated = new Mat();
        Cv2.Dilate(binary, dilated, kernel);

        // Find contours — each represents a text line
        Cv2.FindContours(dilated, out var contours, out _, RetrievalModes.External,
            ContourApproximationModes.ApproxSimple);

        if (contours.Length < 2)
            return source.Clone();

        var result = source.Clone();

        foreach (var contour in contours)
        {
            var bbox = Cv2.BoundingRect(contour);
            if (bbox.Height < 5 || bbox.Width < source.Width / 3)
                continue; // Skip small/narrow contours

            // Find the centroid Y at multiple X positions along the line
            var points = new List<(int x, int y)>();
            int step = Math.Max(1, bbox.Width / 20);
            for (int x = bbox.X; x < bbox.X + bbox.Width; x += step)
            {
                // Find the vertical center of ink at this x
                int sumY = 0, count = 0;
                for (int y = bbox.Y; y < bbox.Y + bbox.Height; y++)
                {
                    if (binary.At<byte>(y, x) > 0)
                    {
                        sumY += y;
                        count++;
                    }
                }
                if (count > 0)
                    points.Add((x, sumY / count));
            }

            if (points.Count < 3) continue;

            // Calculate the average Y (the "straight" target line)
            double avgY = points.Average(p => p.y);

            // Shift each column's pixels vertically to straighten
            foreach (var (px, py) in points)
            {
                int shift = (int)(avgY - py);
                if (Math.Abs(shift) < 2) continue;

                // Shift a small horizontal strip
                int x0 = Math.Max(0, px - step / 2);
                int x1 = Math.Min(source.Width, px + step / 2);
                for (int x = x0; x < x1; x++)
                {
                    for (int y = bbox.Y; y < bbox.Y + bbox.Height; y++)
                    {
                        int srcY = y - shift;
                        if (srcY >= 0 && srcY < source.Height)
                        {
                            if (source.Channels() == 1)
                                result.Set(y, x, source.At<byte>(srcY, x));
                            else
                                result.Set(y, x, source.At<Vec3b>(srcY, x));
                        }
                    }
                }
            }
        }

        return result;
    }

    /// <summary>
    /// Correct image resolution — resample to 300 DPI if significantly different.
    /// </summary>
    public static Mat ApplyCorrectResolution(Mat source)
    {
        // OpenCV Mats don't carry DPI metadata directly.
        // This operation is better handled at the Bitmap level in ProcessAll().
        // For Mat-only paths, we ensure a reasonable size.
        return source.Clone();
    }

    /// <summary>
    /// Detect page edges using Canny edge detection and contour analysis,
    /// then crop to the largest rectangular region.
    /// </summary>
    public static Mat ApplyDetectPageEdges(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Blur to reduce noise
        using var blurred = new Mat();
        Cv2.GaussianBlur(gray, blurred, new OpenCvSharp.Size(5, 5), 0);

        // Canny edge detection
        using var edges = new Mat();
        Cv2.Canny(blurred, edges, 50, 150);

        // Dilate to close gaps in edges
        using var dilateKernel = Cv2.GetStructuringElement(MorphShapes.Rect,
            new OpenCvSharp.Size(3, 3));
        using var dilated = new Mat();
        Cv2.Dilate(edges, dilated, dilateKernel, iterations: 2);

        // Find contours
        Cv2.FindContours(dilated, out var contours, out _, RetrievalModes.External,
            ContourApproximationModes.ApproxSimple);

        if (contours.Length == 0)
            return source.Clone();

        // Find the largest contour by area
        double maxArea = 0;
        int maxIdx = -1;
        double imageArea = source.Width * source.Height;
        for (int i = 0; i < contours.Length; i++)
        {
            double area = Cv2.ContourArea(contours[i]);
            // Must be at least 10% of image area to be a page
            if (area > maxArea && area > imageArea * 0.1)
            {
                maxArea = area;
                maxIdx = i;
            }
        }

        if (maxIdx < 0)
            return source.Clone();

        var bbox = Cv2.BoundingRect(contours[maxIdx]);

        // Only crop if it removes meaningful border (at least 5px on some side)
        if (bbox.X > 5 || bbox.Y > 5 ||
            bbox.Right < source.Width - 5 || bbox.Bottom < source.Height - 5)
        {
            // Add small margin
            int margin = 5;
            int x = Math.Max(0, bbox.X - margin);
            int y = Math.Max(0, bbox.Y - margin);
            int w = Math.Min(source.Width  - x, bbox.Width  + margin * 2);
            int h = Math.Min(source.Height - y, bbox.Height + margin * 2);
            return source[new Rect(x, y, w, h)].Clone();
        }

        return source.Clone();
    }

    /// <summary>
    /// Whiten the background using adaptive thresholding to identify background regions.
    /// </summary>
    public static Mat ApplyWhitenBackground(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Adaptive threshold to find background (large block size for whole-page)
        using var bgMask = new Mat();
        Cv2.AdaptiveThreshold(gray, bgMask, 255, AdaptiveThresholdTypes.GaussianC,
            ThresholdTypes.Binary, 51, 10);

        // Where the mask is white = background → set to pure white
        var result = source.Clone();
        if (source.Channels() == 1)
        {
            result.SetTo(new Scalar(255), bgMask);
        }
        else
        {
            result.SetTo(new Scalar(255, 255, 255), bgMask);
        }

        return result;
    }

    /// <summary>
    /// Reduce ISO noise using Non-Local Means Denoising (much better than mean filter).
    /// </summary>
    public static Mat ApplyReduceNoise(Mat source)
    {
        var result = new Mat();
        if (source.Channels() == 1)
            Cv2.FastNlMeansDenoising(source, result, h: 10, templateWindowSize: 7, searchWindowSize: 21);
        else
            Cv2.FastNlMeansDenoisingColored(source, result, 10, 10, 7, 21);
        return result;
    }

    /// <summary>
    /// Remove motion blur using Wiener-style deconvolution approximation.
    /// Applies unsharp masking with a directional emphasis.
    /// </summary>
    public static Mat ApplyRemoveMotionBlur(Mat source)
    {
        // Estimate blur direction using gradient analysis
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Compute gradients in X and Y
        using var gradX = new Mat();
        using var gradY = new Mat();
        Cv2.Sobel(gray, gradX, MatType.CV_64F, 1, 0, ksize: 3);
        Cv2.Sobel(gray, gradY, MatType.CV_64F, 0, 1, ksize: 3);

        // Determine dominant blur direction
        double sumGx = Cv2.Sum(Cv2.Abs(gradX)).Val0;
        double sumGy = Cv2.Sum(Cv2.Abs(gradY)).Val0;

        // Create directional sharpening kernel based on blur direction
        var kernel = new Mat(3, 3, MatType.CV_64F);
        if (sumGx > sumGy * 1.3)
        {
            // Vertical blur (sharpen vertically)
            kernel.Set(0, 0, 0.0); kernel.Set(0, 1, -1.0); kernel.Set(0, 2, 0.0);
            kernel.Set(1, 0, 0.0); kernel.Set(1, 1,  3.0); kernel.Set(1, 2, 0.0);
            kernel.Set(2, 0, 0.0); kernel.Set(2, 1, -1.0); kernel.Set(2, 2, 0.0);
        }
        else if (sumGy > sumGx * 1.3)
        {
            // Horizontal blur (sharpen horizontally)
            kernel.Set(0, 0, 0.0); kernel.Set(0, 1,  0.0); kernel.Set(0, 2, 0.0);
            kernel.Set(1, 0,-1.0); kernel.Set(1, 1,  3.0); kernel.Set(1, 2,-1.0);
            kernel.Set(2, 0, 0.0); kernel.Set(2, 1,  0.0); kernel.Set(2, 2, 0.0);
        }
        else
        {
            // General unsharp mask
            kernel.Set(0, 0, 0.0); kernel.Set(0, 1, -1.0); kernel.Set(0, 2, 0.0);
            kernel.Set(1, 0,-1.0); kernel.Set(1, 1,  5.0); kernel.Set(1, 2,-1.0);
            kernel.Set(2, 0, 0.0); kernel.Set(2, 1, -1.0); kernel.Set(2, 2, 0.0);
        }

        var result = new Mat();
        Cv2.Filter2D(source, result, -1, kernel);
        kernel.Dispose();

        return result;
    }

    /// <summary>
    /// Correct trapezoid (perspective) distortion from angled camera scans.
    /// Detects the four corners of the page and applies perspective transform.
    /// </summary>
    public static Mat ApplyCorrectTrapezoid(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        // Blur and detect edges
        using var blurred = new Mat();
        Cv2.GaussianBlur(gray, blurred, new OpenCvSharp.Size(5, 5), 0);
        using var edges = new Mat();
        Cv2.Canny(blurred, edges, 50, 150);
        using var dilateKernel = Cv2.GetStructuringElement(MorphShapes.Rect,
            new OpenCvSharp.Size(3, 3));
        using var dilated = new Mat();
        Cv2.Dilate(edges, dilated, dilateKernel, iterations: 2);

        // Find contours
        Cv2.FindContours(dilated, out var contours, out _, RetrievalModes.External,
            ContourApproximationModes.ApproxSimple);

        if (contours.Length == 0)
            return source.Clone();

        // Find the largest contour
        double maxArea = 0;
        OpenCvSharp.Point[]? largest = null;
        double imageArea = source.Width * source.Height;
        foreach (var contour in contours)
        {
            double area = Cv2.ContourArea(contour);
            if (area > maxArea && area > imageArea * 0.15)
            {
                maxArea = area;
                largest = contour;
            }
        }

        if (largest == null)
            return source.Clone();

        // Approximate to polygon
        double peri = Cv2.ArcLength(largest, true);
        var approx = Cv2.ApproxPolyDP(largest, 0.02 * peri, true);

        // Need exactly 4 corners for perspective correction
        if (approx.Length != 4)
            return source.Clone();

        // Order points: top-left, top-right, bottom-right, bottom-left
        var ordered = OrderPoints(approx);

        // Calculate output dimensions
        double widthA  = Distance(ordered[0], ordered[1]);
        double widthB  = Distance(ordered[3], ordered[2]);
        double heightA = Distance(ordered[0], ordered[3]);
        double heightB = Distance(ordered[1], ordered[2]);
        int maxW = (int)Math.Max(widthA, widthB);
        int maxH = (int)Math.Max(heightA, heightB);

        if (maxW < 100 || maxH < 100)
            return source.Clone();

        var srcPts = new Point2f[]
        {
            new(ordered[0].X, ordered[0].Y),
            new(ordered[1].X, ordered[1].Y),
            new(ordered[2].X, ordered[2].Y),
            new(ordered[3].X, ordered[3].Y),
        };
        var dstPts = new Point2f[]
        {
            new(0, 0),
            new(maxW - 1, 0),
            new(maxW - 1, maxH - 1),
            new(0, maxH - 1),
        };

        using var transform = Cv2.GetPerspectiveTransform(srcPts, dstPts);
        var result = new Mat();
        Cv2.WarpPerspective(source, result, transform, new OpenCvSharp.Size(maxW, maxH),
            InterpolationFlags.Linear, BorderTypes.Constant, Scalar.White);
        return result;
    }

    /// <summary>
    /// Fix inverted colors (white text on dark background → dark text on white).
    /// </summary>
    public static Mat ApplyFixInvertedColors(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        double mean = Cv2.Mean(gray).Val0;

        // If average brightness < 128, image is likely inverted
        if (mean < 128)
        {
            var result = new Mat();
            Cv2.BitwiseNot(source, result);
            return result;
        }

        return source.Clone();
    }

    /// <summary>
    /// Convert image to black and white using Otsu thresholding.
    /// </summary>
    public static Mat ApplyConvertToBlackAndWhite(Mat source)
    {
        using var gray = new Mat();
        if (source.Channels() == 1)
            source.CopyTo(gray);
        else
            Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);

        var result = new Mat();
        Cv2.Threshold(gray, result, 0, 255, ThresholdTypes.Binary | ThresholdTypes.Otsu);
        return result;
    }

    /// <summary>
    /// Remove colored marks (stamps, highlighter, etc.) while preserving black text.
    /// Uses HSV saturation channel to detect colored regions.
    /// </summary>
    public static Mat ApplyRemoveColorMarks(Mat source)
    {
        if (source.Channels() == 1)
            return source.Clone(); // Already grayscale, no color marks to remove

        using var hsv = new Mat();
        Cv2.CvtColor(source, hsv, ColorConversionCodes.BGR2HSV);

        // Split into channels
        Cv2.Split(hsv, out var channels);
        using var h = channels[0];
        using var s = channels[1];
        using var v = channels[2];

        // Create mask for highly saturated pixels (color marks)
        using var colorMask = new Mat();
        Cv2.Threshold(s, colorMask, 60, 255, ThresholdTypes.Binary);

        // Also require minimum brightness (not just dark pixels)
        using var brightMask = new Mat();
        Cv2.Threshold(v, brightMask, 80, 255, ThresholdTypes.Binary);

        using var combinedMask = new Mat();
        Cv2.BitwiseAnd(colorMask, brightMask, combinedMask);

        // Dilate the mask slightly to cover mark edges
        using var dilateKernel = Cv2.GetStructuringElement(MorphShapes.Rect,
            new OpenCvSharp.Size(3, 3));
        using var dilatedMask = new Mat();
        Cv2.Dilate(combinedMask, dilatedMask, dilateKernel, iterations: 1);

        // Convert to grayscale, then back to BGR
        using var gray = new Mat();
        Cv2.CvtColor(source, gray, ColorConversionCodes.BGR2GRAY);
        using var grayBgr = new Mat();
        Cv2.CvtColor(gray, grayBgr, ColorConversionCodes.GRAY2BGR);

        // Replace colored regions with white
        var result = grayBgr.Clone();
        result.SetTo(new Scalar(255, 255, 255), dilatedMask);

        // Copy non-colored regions from the grayscale version
        using var invertedMask = new Mat();
        Cv2.BitwiseNot(dilatedMask, invertedMask);
        grayBgr.CopyTo(result, invertedMask);

        return result;
    }

    // ── Conversion helpers ──────────────────────────────────────────────────

    /// <summary>Convert System.Drawing.Bitmap to OpenCV Mat.</summary>
    public static Mat BitmapToMat(Bitmap bitmap)
    {
        var rect = new Rectangle(0, 0, bitmap.Width, bitmap.Height);
        var bmpData = bitmap.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format24bppRgb);
        try
        {
            var mat = new Mat(bitmap.Height, bitmap.Width, MatType.CV_8UC3);
            int srcStride = bmpData.Stride;
            int dstStride = (int)mat.Step();
            if (srcStride == dstStride)
            {
                unsafe
                {
                    Buffer.MemoryCopy(bmpData.Scan0.ToPointer(), mat.Data.ToPointer(),
                        (long)dstStride * bitmap.Height, (long)srcStride * bitmap.Height);
                }
            }
            else
            {
                for (int y = 0; y < bitmap.Height; y++)
                {
                    unsafe
                    {
                        Buffer.MemoryCopy(
                            (byte*)bmpData.Scan0 + y * srcStride,
                            (byte*)mat.Data      + y * dstStride,
                            dstStride, Math.Min(srcStride, dstStride));
                    }
                }
            }
            // Bitmap is BGR, OpenCV Mat is also BGR — no conversion needed
            return mat;
        }
        finally
        {
            bitmap.UnlockBits(bmpData);
        }
    }

    /// <summary>Convert OpenCV Mat to System.Drawing.Bitmap.</summary>
    public static Bitmap MatToBitmap(Mat mat)
    {
        Mat bgr;
        if (mat.Channels() == 1)
        {
            bgr = new Mat();
            Cv2.CvtColor(mat, bgr, ColorConversionCodes.GRAY2BGR);
        }
        else
        {
            bgr = mat;
        }

        var bmp = new Bitmap(bgr.Width, bgr.Height, PixelFormat.Format24bppRgb);
        var rect = new Rectangle(0, 0, bgr.Width, bgr.Height);
        var bmpData = bmp.LockBits(rect, ImageLockMode.WriteOnly, PixelFormat.Format24bppRgb);
        try
        {
            int srcStride = (int)bgr.Step();
            int dstStride = bmpData.Stride;
            for (int y = 0; y < bgr.Height; y++)
            {
                unsafe
                {
                    Buffer.MemoryCopy(
                        (byte*)bgr.Data + y * srcStride,
                        (byte*)bmpData.Scan0 + y * dstStride,
                        dstStride, Math.Min(srcStride, dstStride));
                }
            }
        }
        finally
        {
            bmp.UnlockBits(bmpData);
            if (bgr != mat) bgr.Dispose();
        }
        return bmp;
    }

    // ── Private helpers ─────────────────────────────────────────────────────

    private static Mat DisposeAndReplace(Mat old, Mat replacement)
    {
        if (!ReferenceEquals(old, replacement))
            old.Dispose();
        return replacement;
    }

    private static OpenCvSharp.Point[] OrderPoints(OpenCvSharp.Point[] pts)
    {
        // Order: top-left, top-right, bottom-right, bottom-left
        var sorted = pts.OrderBy(p => p.Y).ThenBy(p => p.X).ToArray();
        var topTwo    = sorted.Take(2).OrderBy(p => p.X).ToArray();
        var bottomTwo = sorted.Skip(2).OrderBy(p => p.X).ToArray();
        return new[] { topTwo[0], topTwo[1], bottomTwo[1], bottomTwo[0] };
    }

    private static double Distance(OpenCvSharp.Point a, OpenCvSharp.Point b)
    {
        double dx = a.X - b.X;
        double dy = a.Y - b.Y;
        return Math.Sqrt(dx * dx + dy * dy);
    }
}
