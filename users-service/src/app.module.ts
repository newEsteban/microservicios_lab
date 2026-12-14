import { Module } from '@nestjs/common';
import { TypeOrmModule } from '@nestjs/typeorm';
import { UsersModule } from './users/users.module';

@Module({
  imports: [
    TypeOrmModule.forRoot({
      type: 'postgres',
      url: process.env.DATABASE_URL,
      schema: 'users', // schema propio dentro de la BD compartida
      autoLoadEntities: true,
      // SOLO LAB: crea/ajusta tablas automáticamente. En producción usa migraciones.
      synchronize: true,
      retryAttempts: 10,
      retryDelay: 2000,
    }),
    UsersModule,
  ],
})
export class AppModule {}
