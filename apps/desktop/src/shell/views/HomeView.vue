<script setup lang="ts">
import HomeScreen from '../../screens/home/HomeScreen.vue';
import { useShell } from '../context';

const { connection, navigation } = useShell();
const { notice } = navigation;
const state = connection.connection;
</script>

<template>
  <HomeScreen
    :connection="state"
    :notice
    @connect="navigation.openConnect"
    @dismiss-notice="navigation.dismissNotice"
  />
</template>
