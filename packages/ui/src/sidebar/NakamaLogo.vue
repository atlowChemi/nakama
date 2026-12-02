<template>
  <!-- The app icon's drawing ("the crook", from the design's Icon board), decorative here: the
       wordmark or the sidebar's label names it. -->
  <svg
    class="logo"
    viewBox="0 0 100 100"
    width="28"
    height="28"
    aria-hidden="true"
    focusable="false"
  >
    <rect x="2" y="2" width="96" height="96" rx="22" fill="#171A21" />
    <circle cx="30" cy="72" r="10" fill="#E9EBEF" />
    <circle cx="47" cy="77" r="8.5" fill="#E9EBEF" />
    <circle cx="26.5" cy="71" r="1.8" fill="#171A21" />
    <circle cx="33.5" cy="71" r="1.8" fill="#171A21" />
    <circle cx="44" cy="76" r="1.6" fill="#171A21" />
    <circle cx="50" cy="76" r="1.6" fill="#171A21" />
    <path
      d="M66 88 V40 A16 16 0 0 0 34 40 V44"
      stroke="#E9EBEF"
      stroke-width="6.5"
      fill="none"
      stroke-linecap="round"
    />
    <circle cx="50" cy="46" r="10" fill="#F5B44A" />
    <circle cx="46.5" cy="45" r="1.9" fill="#171A21" />
    <circle cx="53.5" cy="45" r="1.9" fill="#171A21" />
    <path
      d="M46 50.5 Q50 48.5 54 50.5"
      stroke="#171A21"
      stroke-width="1.8"
      fill="none"
      stroke-linecap="round"
    />
  </svg>
</template>

<style scoped>
.logo {
  flex: none;
}
</style>
