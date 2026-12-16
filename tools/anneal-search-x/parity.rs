#[path = "lib.rs"]
mod model;

use exile_core::{detect::search_region, geometry::PhysicalRect};
use model::clip_x;

fn check_x(x: i32, width: u32, client_width: u32) {
    let start = i64::from(x);
    let limit = i64::from(client_width);
    let left = clip_x(start - 8, limit);
    let right = clip_x(start + i64::from(width) + 8, limit);
    assert!(0 <= left && left <= right && right <= limit);

    // 실제 함수의 축소 변환이 x나 너비를 잃지 않는지도 검사한다.
    let expected = (
        i32::try_from(left).unwrap(),
        u32::try_from(right - left).unwrap(),
    );
    let actual = search_region(
        PhysicalRect {
            x,
            y: 0,
            width,
            height: 1,
        },
        (client_width, 1),
    );
    assert_eq!(
        (actual.x, actual.width),
        expected,
        "x={x}, width={width}, client_width={client_width}"
    );
}

#[test]
fn scalar_model_matches_clamp_at_integer_edges() {
    for limit in [0, 1, 8, i64::from(u32::MAX), i64::MAX] {
        for raw in [
            i64::MIN,
            -1,
            0,
            1,
            limit.saturating_sub(1),
            limit,
            limit.saturating_add(1),
            i64::MAX,
        ] {
            assert_eq!(clip_x(raw, limit), raw.clamp(0, limit), "{raw}, {limit}");
        }
    }
}

#[test]
fn x_model_matches_core_on_boundary_grid() {
    for x in [
        i32::MIN,
        i32::MIN + 1,
        -25,
        -24,
        -23,
        -9,
        -8,
        -7,
        -1,
        0,
        1,
        7,
        8,
        9,
        15,
        16,
        17,
        31,
        32,
        33,
        i32::MAX - 8,
        i32::MAX,
    ] {
        for width in [
            0,
            1,
            7,
            8,
            9,
            17,
            32,
            i32::MAX as u32,
            u32::MAX - 8,
            u32::MAX,
        ] {
            for limit in [
                0,
                1,
                7,
                8,
                9,
                16,
                17,
                32,
                1920,
                i32::MAX as u32,
                1 << 31,
                u32::MAX,
            ] {
                check_x(x, width, limit);
            }
        }
    }
}

#[test]
fn x_model_matches_core_on_seeded_inputs() {
    let mut seed = 0x8294_e250_978a_86d5_u64;
    for _ in 0..50_000 {
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as u32
        };
        check_x(next() as i32, next(), next());
    }
}
