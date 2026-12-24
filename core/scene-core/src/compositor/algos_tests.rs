use super::*;

fn gray(w: u32, h: u32, values: &[f32]) -> FloatImage {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for &v in values {
        data.extend_from_slice(&[v, v, v, 1.0]);
    }
    FloatImage {
        width: w,
        height: h,
        data,
    }
}

#[test]
fn gaussian_kernel_is_normalized_symmetric_with_analytic_ratio() {
    let k = gaussian_kernel_1d(1.0).unwrap();
    assert_eq!(k.len(), 7, "3 sigma at sigma=1 -> radius 3");
    let sum: f32 = k.iter().sum();
    assert!((sum - 1.0).abs() < 1e-6, "normalized: {sum}");
    for i in 0..3 {
        assert!((k[i] - k[6 - i]).abs() < 1e-7, "symmetric at {i}");
    }
    let ratio = k[4] / k[3];
    assert!((ratio - (-0.5f32).exp()).abs() < 1e-6, "ratio {ratio}");
    assert!(gaussian_kernel_1d(0.0).is_err());
    assert!(gaussian_kernel_1d(-1.0).is_err());
    assert!(gaussian_kernel_1d(f32::NAN).is_err());
}

#[test]
fn sat_box_matches_naive_impulse_spread() {
    let img = gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]);
    let out = box_blur_sat(&img, 1);
    let want = [0.0f32, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0];
    for x in 0..5 {
        assert!(
            (out.data[x * 4] - want[x]).abs() < 1e-6,
            "sat x={x} {} != {}",
            out.data[x * 4],
            want[x]
        );
    }
    assert_eq!(box_blur_sat(&img, 0).data, img.data);
}

#[test]
fn separable_identity_kernel_and_sobel_magnitude() {
    let img = gray(2, 2, &[0.25, 0.5, 0.75, 1.0]);
    let ident = convolve_separable(&img, &[0.0, 1.0, 0.0], &[0.0, 1.0, 0.0]).unwrap();
    assert_eq!(ident.data, img.data);

    let mut step = Vec::new();
    for row in 0..3 {
        for col in 0..3 {
            let v = if col == 2 { 1.0 } else { 0.0 };
            step.push(v);
            let _ = row;
        }
    }
    let img = gray(3, 3, &step);
    let out = filter_image(&img, FilterKind::Sobel, 1.0);
    let center = (1 * 3 + 1) * 4;
    assert!((out.data[center] - 4.0).abs() < 1e-6, "sobel center: {}", out.data[center]);
    assert!((out.data[center + 3] - 1.0).abs() < 1e-6, "alpha preserved");

    let flat = gray(3, 3, &[0.4; 9]);
    let soft = filter_image(&flat, FilterKind::Soften, 1.0);
    assert!((soft.data[center] - 0.4).abs() < 1e-6);
    let imp = gray(3, 3, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    let sharp = filter_image(&imp, FilterKind::SharpenBox, 1.0);
    assert!((sharp.data[center] - 9.0).abs() < 1e-6, "sharpen center: {}", sharp.data[center]);
}
