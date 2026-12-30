import { expect, test } from "vitest";
import { type NameAt, NameHover, type Over } from "../src/app/name-hover";

const MARA = { from: 10, to: 14 };
const TOBIAS = { from: 30, to: 36 };

class Desk {
  hover = new NameHover<NameAt>();
  now = 0;
  point(x: number, over?: Over<NameAt>, blocked = false) {
    this.hover.moved({ x, y: 50 }, over, blocked, this.now);
    return this;
  }
  wait(ms: number) {
    this.now += ms;
    this.hover.tick(this.now);
    return this;
  }
  get shown() {
    return this.hover.open;
  }
}
const onMara = () => new Desk().point(10, MARA).wait(400);

test("a name opens its card after a rest", () => {
  const desk = new Desk().point(10, MARA).wait(399);
  expect(desk.shown).toBeUndefined();
  expect(desk.wait(1).shown).toEqual(MARA);
  expect(desk.hover.deadline).toBeUndefined();
});

test("a moving pointer is not resting, but a trembling one is", () => {
  const desk = new Desk().point(10, MARA).wait(300).point(20, MARA).wait(300);
  expect(desk.shown).toBeUndefined();
  expect(desk.point(22, MARA).wait(100).shown).toEqual(MARA);
});

test("passing over a name opens nothing", () => {
  expect(new Desk().point(10, MARA).wait(200).point(50).wait(1000).shown).toBeUndefined();
});

test("nothing opens while dragging, selecting or composing", () => {
  expect(new Desk().point(10, MARA, true).wait(1000).shown).toBeUndefined();
});

test("text arriving beneath a still pointer opens nothing", () => {
  const desk = new Desk().point(10);
  desk.hover.textMoved();
  expect(desk.point(10, MARA).wait(1000).shown).toBeUndefined();
  expect(desk.point(11, MARA).wait(400).shown).toEqual(MARA);
});

test("typing stops a rest", () => {
  const desk = new Desk().point(10, MARA).wait(300);
  desk.hover.textMoved();
  expect(desk.wait(1000).shown).toBeUndefined();
});

test("the pointer can cross to the card and leave it", () => {
  const desk = onMara().point(10.5).wait(200).point(11, "card").wait(5000);
  expect(desk.shown).toEqual(MARA);
  expect(desk.point(90).wait(299).shown).toEqual(MARA);
  expect(desk.wait(1).shown).toBeUndefined();
});

test("wandering outside does not keep it open", () => {
  expect(onMara().point(50).wait(200).point(60).wait(100).shown).toBeUndefined();
});

test("another name takes over after its own rest", () => {
  const desk = onMara().point(60, TOBIAS).wait(300);
  expect(desk.shown).toBeUndefined();
  expect(desk.wait(100).shown).toEqual(TOBIAS);
});

test("a dismissed card stays away until the pointer has left the name", () => {
  const desk = onMara();
  desk.hover.dismiss();
  expect(desk.point(12, MARA).wait(1000).shown).toBeUndefined();
  expect(desk.point(50).point(12, MARA).wait(400).shown).toEqual(MARA);
});

test("a click before the card opens declines it", () => {
  const desk = new Desk().point(10, MARA).wait(100);
  desk.hover.dismiss();
  desk.hover.dismiss();
  expect(desk.point(11, MARA).wait(1000).shown).toBeUndefined();
});

test("a card opened from the keyboard waits for the pointer to visit it", () => {
  const desk = new Desk().point(90);
  desk.hover.openAt(MARA);
  expect(desk.point(80).wait(5000).shown).toEqual(MARA);
  expect(desk.point(20, "card").point(80).wait(300).shown).toBeUndefined();
});

test("a card that shrinks away from the pointer stays open", () => {
  const desk = onMara().point(20, "card");
  desk.hover.cardReplaced();
  expect(desk.point(21).wait(1000).shown).toEqual(MARA);
});

test("leaving the window closes the card", () => {
  const desk = onMara();
  desk.hover.pointerLeft(desk.now);
  expect(desk.wait(300).shown).toBeUndefined();
});
