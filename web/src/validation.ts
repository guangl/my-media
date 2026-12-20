// Keep native constraint checks and submit blocking, replacing only the browser tooltip.
type Field = HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;

function message(field: Field) {
  const label = field.labels?.[0]?.textContent?.replace(/\s*\*\s*$/, "").trim();
  const state = field.validity;
  if (state.badInput) return "请输入有效数字";
  if (state.valueMissing) return label ? "请填写" + label : "请填写此项";
  if (field instanceof HTMLInputElement) {
    if (state.rangeUnderflow) return "最小值为 " + field.min;
    if (state.rangeOverflow) return "最大值为 " + field.max;
    if (state.stepMismatch) return "请输入符合步长的数值";
    if (field.type === "url") return "请输入完整网址";
    if (field.type === "email") return "请输入有效的邮箱地址";
  }
  return state.customError ? field.validationMessage : "请检查输入格式";
}

let sequence = 0;
let focusing = false;
export function installValidation() {
  document.addEventListener(
    "invalid",
    (event) => {
      const field = event.target;
      if (
        !(
          field instanceof HTMLInputElement ||
          field instanceof HTMLTextAreaElement ||
          field instanceof HTMLSelectElement
        ) ||
        event.defaultPrevented
      )
        return;
      const wrapper = field.closest(".mantine-InputWrapper-root") ?? field.parentElement;
      if (!wrapper) return;
      event.preventDefault();
      if (!focusing) {
        focusing = true;
        queueMicrotask(() => {
          focusing = false;
          field.focus();
        });
      }
      if (field.dataset.feedback) return;
      const hint = document.createElement("div");
      hint.id = "feedback-" + ++sequence;
      hint.className = "fieldFeedback";
      hint.setAttribute("role", "alert");
      field.dataset.feedback = hint.id;
      const previous = field.getAttribute("aria-describedby");
      const invalid = field.getAttribute("aria-invalid");
      field.setAttribute("aria-invalid", "true");
      field.setAttribute("aria-describedby", [previous, hint.id].filter(Boolean).join(" "));
      wrapper.append(hint);
      hint.textContent = message(field);
      const clear = () => {
        hint.remove();
        delete field.dataset.feedback;
        if (previous) field.setAttribute("aria-describedby", previous);
        else field.removeAttribute("aria-describedby");
        if (invalid) field.setAttribute("aria-invalid", invalid);
        else field.removeAttribute("aria-invalid");
        field.removeEventListener("input", update);
        field.removeEventListener("change", update);
        field.form?.removeEventListener("reset", clear);
      };
      const update = () => {
        if (field.validity.valid) clear();
        else hint.textContent = message(field);
      };
      field.addEventListener("input", update);
      field.addEventListener("change", update);
      field.form?.addEventListener("reset", clear);
    },
    true,
  );
}
