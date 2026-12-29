mod motor;
use motor::motor_control;

fn main() {
    let target_speed = 1200;
    let duty = on_timer_tick(target_speed);
    println!("Duty = {duty}");
}

fn on_timer_tick(target_speed: i32) -> u16 {
    let measured = sample_speed();
    motor_control(target_speed, measured)
}

fn sample_speed() -> i32 {
    1030
}
