// Makes a light glow brighter and dimmer.
let base = 4.0;
let amount = 3.0;
let speed = 3.0;

fn Update() {
    light.intensity = this.base + Mathf.Sin(Time.time * this.speed) * this.amount;
}
