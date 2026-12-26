# macOS CoreGraphics Empirical Optical Dilation Analysis (24H241, arm64)

## 1. Nested Model Selection (Pure Linear-Light Coverage `linear_bow`)

### AppleFontSmoothing = 0 (`n = 11576` stem cross-sections)

| Model | Params | R² | RMSE (px) | MAE (px) | ΔRMSE | F vs prev | p-value |
|---|---:|---:|---:|---:|---:|---:|---:|
| Model 1: Size-only isotropic | 7 | 0.9902 | 0.01492 | 0.00860 | — | — | — |
| Model 2: Size + Anisotropic H/V | 14 | 0.9913 | 0.01408 | 0.00815 | -0.00085 | 204.73 | 1.31e-287 |
| Model 3: Size + Aniso + Weight | 20 | 0.9916 | 0.01383 | 0.00814 | -0.00025 | 69.93 | 6.71e-86 |
| Model 4: Size + Aniso + Weight + Geometry | 26 | 0.9918 | 0.01371 | 0.00809 | -0.00012 | 34.02 | 5.91e-41 |

- **Closest Clearstem `darkening-parameters` fit:** `500,100,1000,120,1667,390,12000,0`, `sy/sx = 0.990` (RMSE = `0.13338` px)

### AppleFontSmoothing = 1 (`n = 11576` stem cross-sections)

| Model | Params | R² | RMSE (px) | MAE (px) | ΔRMSE | F vs prev | p-value |
|---|---:|---:|---:|---:|---:|---:|---:|
| Model 1: Size-only isotropic | 7 | 0.9902 | 0.01492 | 0.00860 | — | — | — |
| Model 2: Size + Anisotropic H/V | 14 | 0.9913 | 0.01408 | 0.00815 | -0.00085 | 204.73 | 1.31e-287 |
| Model 3: Size + Aniso + Weight | 20 | 0.9916 | 0.01383 | 0.00814 | -0.00025 | 69.93 | 6.71e-86 |
| Model 4: Size + Aniso + Weight + Geometry | 26 | 0.9918 | 0.01371 | 0.00809 | -0.00012 | 34.02 | 5.91e-41 |

- **Closest Clearstem `darkening-parameters` fit:** `500,100,1000,120,1667,390,12000,0`, `sy/sx = 0.990` (RMSE = `0.13338` px)

### AppleFontSmoothing = 2 (`n = 11576` stem cross-sections)

| Model | Params | R² | RMSE (px) | MAE (px) | ΔRMSE | F vs prev | p-value |
|---|---:|---:|---:|---:|---:|---:|---:|
| Model 1: Size-only isotropic | 7 | 0.9902 | 0.01492 | 0.00860 | — | — | — |
| Model 2: Size + Anisotropic H/V | 14 | 0.9913 | 0.01408 | 0.00815 | -0.00085 | 204.73 | 1.31e-287 |
| Model 3: Size + Aniso + Weight | 20 | 0.9916 | 0.01383 | 0.00814 | -0.00025 | 69.93 | 6.71e-86 |
| Model 4: Size + Aniso + Weight + Geometry | 26 | 0.9918 | 0.01371 | 0.00809 | -0.00012 | 34.02 | 5.91e-41 |

- **Closest Clearstem `darkening-parameters` fit:** `500,100,1000,120,1667,390,12000,0`, `sy/sx = 0.990` (RMSE = `0.13338` px)

### AppleFontSmoothing = 3 (`n = 11576` stem cross-sections)

| Model | Params | R² | RMSE (px) | MAE (px) | ΔRMSE | F vs prev | p-value |
|---|---:|---:|---:|---:|---:|---:|---:|
| Model 1: Size-only isotropic | 7 | 0.9902 | 0.01492 | 0.00860 | — | — | — |
| Model 2: Size + Anisotropic H/V | 14 | 0.9913 | 0.01408 | 0.00815 | -0.00085 | 204.73 | 1.31e-287 |
| Model 3: Size + Aniso + Weight | 20 | 0.9916 | 0.01383 | 0.00814 | -0.00025 | 69.93 | 6.71e-86 |
| Model 4: Size + Aniso + Weight + Geometry | 26 | 0.9918 | 0.01371 | 0.00809 | -0.00012 | 34.02 | 5.91e-41 |

- **Closest Clearstem `darkening-parameters` fit:** `500,100,1000,120,1667,390,12000,0`, `sy/sx = 0.990` (RMSE = `0.13338` px)

## 2. Rendering Contexts & `alpha_only` vs. `linear_bow` Verification

| Level | `alpha_only` vs `linear_bow` (nosmooth max diff) | `alpha_only` vs `linear_bow` (smooth max diff) | `Δw_v` `alpha_only` | `Δw_v` `linear_bow` | `Δw_v` `linear_wob` | `Δw_v` `srgb_bow` | `srgb_bow` max chroma |
|---|---:|---:|---:|---:|---:|---:|---:|
| 0 | 0 | 0 | +0.1655 px | +0.1655 px | +0.4523 px | +0.1655 px | 0 |
| 1 | 0 | 0 | +0.1655 px | +0.1655 px | +0.4523 px | +0.1655 px | 0 |
| 2 | 0 | 0 | +0.1655 px | +0.1655 px | +0.4523 px | +0.1655 px | 0 |
| 3 | 0 | 0 | +0.1655 px | +0.1655 px | +0.4523 px | +0.1655 px | 0 |

## 3. Subpixel Positioning & Quantization Buckets (14 ppem, 1/16 px steps)

| Smooth | SubpxPos | SubpxQuant | Median Distinct Bitmaps (/16) | Mean Energy Swing (%) | Mean Max Centroid Err (px) |
|---:|---:|---:|---:|---:|---:|
| 0 | 0 | 0 | 1 | 0.00% | 0.9375 |
| 0 | 0 | 1 | 1 | 0.00% | 0.9375 |
| 0 | 1 | 0 | 16 | 9.70% | 0.0426 |
| 0 | 1 | 1 | 3 | 7.58% | 0.3215 |
| 1 | 0 | 0 | 1 | 0.00% | 0.9375 |
| 1 | 0 | 1 | 1 | 0.00% | 0.9375 |
| 1 | 1 | 0 | 16 | 5.94% | 0.0449 |
| 1 | 1 | 1 | 3 | 3.96% | 0.3240 |

