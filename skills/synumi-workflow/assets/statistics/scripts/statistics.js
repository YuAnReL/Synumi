import { extent, mean } from "d3-array";

export function run(input) {
  const values = (input.text ?? "").split(/[,\s]+/).filter(Boolean).map(Number);
  if (!values.length || values.some(value => !Number.isFinite(value))) {
    throw new Error("Enter finite numbers separated by commas or spaces.");
  }
  const [min, max] = extent(values);
  return { text: JSON.stringify({ count: values.length, min, max, mean: mean(values) }) };
}
