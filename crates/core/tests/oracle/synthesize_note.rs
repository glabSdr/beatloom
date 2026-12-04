// GENERATED: verbatim slices of tests/reference/guitar_synth.rs (the console oracle), split by
// the marker lines below. `oracle_extract_is_verbatim` checks every slice is still a substring
// of the reference file. Do not edit; regenerate with sed if the reference ever moves.
// ---- slice ----
use std::f64::consts::PI;
// ---- slice ----
const SAMPLE_RATE: u32 = 44100;
// ---- slice ----
fn synthesize_note(freq: f64, duration_secs: f64, volume: f64, decay: f64) -> Vec<f64> {
    let num_samples = (SAMPLE_RATE as f64 * duration_secs) as usize;
    let mut samples = Vec::with_capacity(num_samples);

    // ── Обертоновый ряд ────────────────────────────────────────────────
    // (номер гармоники, относительная амплитуда, множитель затухания)
    // Амплитуды моделируют щипковую струну: нечётные обертоны сильнее,
    // общий спад примерно как 1/n с «горбами» на 2-й и 5-й.
    let harmonics: &[(f64, f64, f64)] = &[
        // (n,  амплитуда, decay_mult)
        (1.0,   1.000,  1.0),   // фундамент
        (2.0,   0.500,  1.3),   // октава — мощная, характерный «рык»
        (3.0,   0.350,  1.6),   // квинта через октаву
        (4.0,   0.200,  2.0),   // две октавы
        (5.0,   0.180,  2.4),   // большая терция через две октавы
        (6.0,   0.120,  2.8),   // тройная октава (= 2×3)
        (7.0,   0.090,  3.2),   // малая септима (натуральная)
        (8.0,   0.060,  3.6),   // четвертая октава
        (9.0,   0.045,  4.0),   // большая секунда через 3 октавы
        (10.0,  0.030,  4.5),
        (11.0,  0.020,  5.0),
        (12.0,  0.012,  5.5),   // «воздух» в верхнем спектре
    ];

    // Коэффициент негармоничности (inharmonicity).
    // У реальной струны: B = π³·d⁴·E / (64·L²·T)
    // Типичное значение для бас-струны ≈ 0.0001–0.0003
    // Для гитарной струны чуть больше ≈ 0.0003–0.0008
    let inharmonicity: f64 = if freq < 100.0 { 0.00015 } else { 0.00045 };

    // Нормализатор: сумма амплитуд всех компонентов
    let amp_sum: f64 = harmonics.iter().map(|h| h.1).sum::<f64>() + 0.25; // +0.25 на шум атаки

    // Простой LCG-генератор шума (детерминированный, без зависимостей)
    let mut noise_state: u32 = (freq * 1000.0) as u32 ^ 0xDEAD_BEEF;

    for i in 0..num_samples {
        let t = i as f64 / SAMPLE_RATE as f64;

        // ── Огибающая атаки ────────────────────────────────────────────
        // Быстрый подъём ~3 мс (щипок), затем основное затухание
        let attack_time = 0.003;
        let attack_env = if t < attack_time {
            // Плавный подъём (квадратичный — мягче линейного)
            let r = t / attack_time;
            r * r
        } else {
            1.0
        };

        // ── Обертоны с индивидуальным затуханием и негармоничностью ─────
        let mut signal = 0.0;
        for &(n, amp, decay_mult) in harmonics {
            // Формула Флетчера: f_n = n * f0 * sqrt(1 + B * n²)
            // Высокие обертоны слегка завышены — это даёт «живой» звук
            let partial_freq = n * freq * (1.0 + inharmonicity * n * n).sqrt();

            // Не генерируем обертоны выше Найквиста (22050 Гц)
            if partial_freq >= SAMPLE_RATE as f64 / 2.0 {
                continue;
            }

            // Каждый обертон затухает быстрее: decay * decay_mult
            let partial_env = (-decay * decay_mult * t).exp();

            signal += amp * partial_env * (2.0 * PI * partial_freq * t).sin();
        }

        // ── Шум атаки (щипок / удар медиатора) ────────────────────────
        // Широкополосный шум с быстрым спадом — имитирует контакт
        // пальца/медиатора со струной и кратковременный стук о лад
        let pluck_noise = if t < 0.015 {
            // LCG: x' = (a*x + c) mod m
            noise_state = noise_state.wrapping_mul(1664525).wrapping_add(1013904223);
            let raw_noise = (noise_state as f64 / u32::MAX as f64) * 2.0 - 1.0;

            // Огибающая шума: резкий пик и быстрый спад
            let noise_env = (1.0 - t / 0.015) * (1.0 - t / 0.015);
            0.25 * raw_noise * noise_env
        } else {
            0.0
        };

        // ── Резонанс корпуса ───────────────────────────────────────────
        // Лёгкий низкочастотный гул — корпус инструмента откликается
        // на основной тон. Частота резонанса ~90 Гц (типична для бас-гитары)
        let body_freq = 90.0;
        let body_resonance = 0.04 * (-decay * 0.5 * t).exp()
            * (2.0 * PI * body_freq * t).sin()
            * (if freq < 200.0 { 1.0 } else { 0.3 }); // меньше для высоких нот

        // ── Микровибрато ───────────────────────────────────────────────
        // После атаки струна слегка колеблется по высоте (~5 Гц, ±1–2 цента)
        // Нарастает постепенно, как при игре пальцем
        let vibrato_onset = 0.08; // вибрато включается через 80 мс
        let vibrato_depth = if t > vibrato_onset {
            let blend = ((t - vibrato_onset) * 4.0).min(1.0); // нарастание
            blend * 0.002 * (2.0 * PI * 5.0 * t).sin() // ±0.2% частоты
        } else {
            0.0
        };
        // Вибрато применяется как лёгкая FM-модуляция к фундаменту
        let vibrato_contribution = 0.05 * (-decay * t).exp()
            * (2.0 * PI * freq * (1.0 + vibrato_depth) * t).sin();

        // ── Сборка сигнала ─────────────────────────────────────────────
        let sample = volume * attack_env
            * (signal + pluck_noise + body_resonance + vibrato_contribution)
            / amp_sum;

        samples.push(sample.clamp(-1.0, 1.0));
    }

    samples
}
