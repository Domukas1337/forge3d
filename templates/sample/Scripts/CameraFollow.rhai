// Smoothly follows another object.
let target = "Player";
let offset = Vector3(0, 4, -8);
let smooth = 4.0;
let sensitivity = 2;

fn Update() {
    let t = GameObject.Find(this.target);
    if t == () { return; }
    let goal = t.transform.position + this.offset;
    transform.position = Vector3.Lerp(transform.position, goal, this.smooth * Time.deltaTime);
    transform.LookAt(t.transform.position);

	let rotateHorizontal = Input.GetAxis("Mouse X");
	let rotateVertical = Input.GetAxis("Mouse Y");
}
