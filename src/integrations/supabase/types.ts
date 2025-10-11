export type Json =
  | string
  | number
  | boolean
  | null
  | { [key: string]: Json | undefined }
  | Json[]

export type Database = {
  // Allows to automatically instantiate createClient with right options
  // instead of createClient<Database, { PostgrestVersion: 'XX' }>(URL, KEY)
  __InternalSupabase: {
    PostgrestVersion: "13.0.4"
  }
  public: {
    Tables: {
      cleaning_logs: {
        Row: {
          cleaned_file_path: string | null
          created_at: string
          dataset_id: string
          id: string
          issues_found: Json | null
          rows_cleaned: number
          rows_removed: number
          rules_applied: Json
        }
        Insert: {
          cleaned_file_path?: string | null
          created_at?: string
          dataset_id: string
          id?: string
          issues_found?: Json | null
          rows_cleaned?: number
          rows_removed?: number
          rules_applied: Json
        }
        Update: {
          cleaned_file_path?: string | null
          created_at?: string
          dataset_id?: string
          id?: string
          issues_found?: Json | null
          rows_cleaned?: number
          rows_removed?: number
          rules_applied?: Json
        }
        Relationships: [
          {
            foreignKeyName: "cleaning_logs_dataset_id_fkey"
            columns: ["dataset_id"]
            isOneToOne: false
            referencedRelation: "datasets"
            referencedColumns: ["id"]
          },
        ]
      }
      datasets: {
        Row: {
          created_at: string
          file_name: string
          file_size: number
          file_type: string
          id: string
          row_count: number
          status: string
          storage_path: string | null
          updated_at: string
          user_id: string
        }
        Insert: {
          created_at?: string
          file_name: string
          file_size: number
          file_type: string
          id?: string
          row_count: number
          status?: string
          storage_path?: string | null
          updated_at?: string
          user_id: string
        }
        Update: {
          created_at?: string
          file_name?: string
          file_size?: number
          file_type?: string
          id?: string
          row_count?: number
          status?: string
          storage_path?: string | null
          updated_at?: string
          user_id?: string
        }
        Relationships: []
      }
      guest_book: {
        Row: {
          created_at: string | null
          id: number
          nama: string
          pesan: string
        }
        Insert: {
          created_at?: string | null
          id?: number
          nama: string
          pesan: string
        }
        Update: {
          created_at?: string | null
          id?: number
          nama?: string
          pesan?: string
        }
        Relationships: []
      }
      kos_bookings: {
        Row: {
          check_in_date: string
          check_out_date: string | null
          created_at: string
          id: string
          kos_id: string
          monthly_price: number
          notes: string | null
          status: string | null
          tenant_id: string
          updated_at: string
        }
        Insert: {
          check_in_date: string
          check_out_date?: string | null
          created_at?: string
          id?: string
          kos_id: string
          monthly_price: number
          notes?: string | null
          status?: string | null
          tenant_id: string
          updated_at?: string
        }
        Update: {
          check_in_date?: string
          check_out_date?: string | null
          created_at?: string
          id?: string
          kos_id?: string
          monthly_price?: number
          notes?: string | null
          status?: string | null
          tenant_id?: string
          updated_at?: string
        }
        Relationships: [
          {
            foreignKeyName: "kos_bookings_kos_id_fkey"
            columns: ["kos_id"]
            isOneToOne: false
            referencedRelation: "kos_listings"
            referencedColumns: ["id"]
          },
          {
            foreignKeyName: "kos_bookings_tenant_id_fkey"
            columns: ["tenant_id"]
            isOneToOne: false
            referencedRelation: "profiles"
            referencedColumns: ["id"]
          },
        ]
      }
      kos_images: {
        Row: {
          created_at: string
          id: string
          image_url: string
          is_primary: boolean | null
          kos_id: string
        }
        Insert: {
          created_at?: string
          id?: string
          image_url: string
          is_primary?: boolean | null
          kos_id: string
        }
        Update: {
          created_at?: string
          id?: string
          image_url?: string
          is_primary?: boolean | null
          kos_id?: string
        }
        Relationships: [
          {
            foreignKeyName: "kos_images_kos_id_fkey"
            columns: ["kos_id"]
            isOneToOne: false
            referencedRelation: "kos_listings"
            referencedColumns: ["id"]
          },
        ]
      }
      kos_listings: {
        Row: {
          address: string
          available_rooms: number
          city: string
          created_at: string
          description: string | null
          district: string
          facilities: string[] | null
          id: string
          images: string[] | null
          is_active: boolean | null
          is_verified: boolean | null
          latitude: number | null
          longitude: number | null
          owner_id: string
          price_daily: number | null
          price_monthly: number
          room_type: string
          rules: string[] | null
          title: string
          total_rooms: number
          updated_at: string
        }
        Insert: {
          address: string
          available_rooms: number
          city?: string
          created_at?: string
          description?: string | null
          district: string
          facilities?: string[] | null
          id?: string
          images?: string[] | null
          is_active?: boolean | null
          is_verified?: boolean | null
          latitude?: number | null
          longitude?: number | null
          owner_id: string
          price_daily?: number | null
          price_monthly: number
          room_type: string
          rules?: string[] | null
          title: string
          total_rooms: number
          updated_at?: string
        }
        Update: {
          address?: string
          available_rooms?: number
          city?: string
          created_at?: string
          description?: string | null
          district?: string
          facilities?: string[] | null
          id?: string
          images?: string[] | null
          is_active?: boolean | null
          is_verified?: boolean | null
          latitude?: number | null
          longitude?: number | null
          owner_id?: string
          price_daily?: number | null
          price_monthly?: number
          room_type?: string
          rules?: string[] | null
          title?: string
          total_rooms?: number
          updated_at?: string
        }
        Relationships: [
          {
            foreignKeyName: "kos_listings_owner_id_fkey"
            columns: ["owner_id"]
            isOneToOne: false
            referencedRelation: "profiles"
            referencedColumns: ["id"]
          },
        ]
      }
      kos_reviews: {
        Row: {
          comment: string | null
          created_at: string
          id: string
          is_verified: boolean | null
          kos_id: string
          rating: number
          reviewer_id: string
          title: string | null
          updated_at: string
        }
        Insert: {
          comment?: string | null
          created_at?: string
          id?: string
          is_verified?: boolean | null
          kos_id: string
          rating: number
          reviewer_id: string
          title?: string | null
          updated_at?: string
        }
        Update: {
          comment?: string | null
          created_at?: string
          id?: string
          is_verified?: boolean | null
          kos_id?: string
          rating?: number
          reviewer_id?: string
          title?: string | null
          updated_at?: string
        }
        Relationships: [
          {
            foreignKeyName: "kos_reviews_kos_id_fkey"
            columns: ["kos_id"]
            isOneToOne: false
            referencedRelation: "kos_listings"
            referencedColumns: ["id"]
          },
          {
            foreignKeyName: "kos_reviews_reviewer_id_fkey"
            columns: ["reviewer_id"]
            isOneToOne: false
            referencedRelation: "profiles"
            referencedColumns: ["id"]
          },
        ]
      }
      profiles: {
        Row: {
          avatar_url: string | null
          created_at: string
          email: string
          full_name: string | null
          id: string
          phone: string | null
          role: string | null
          role_code: string | null
          updated_at: string
          user_type: string | null
          username: string | null
        }
        Insert: {
          avatar_url?: string | null
          created_at?: string
          email: string
          full_name?: string | null
          id: string
          phone?: string | null
          role?: string | null
          role_code?: string | null
          updated_at?: string
          user_type?: string | null
          username?: string | null
        }
        Update: {
          avatar_url?: string | null
          created_at?: string
          email?: string
          full_name?: string | null
          id?: string
          phone?: string | null
          role?: string | null
          role_code?: string | null
          updated_at?: string
          user_type?: string | null
          username?: string | null
        }
        Relationships: []
      }
      project_assets: {
        Row: {
          created_at: string
          description: string | null
          file_name: string
          file_path: string
          file_size: number
          file_type: string
          id: string
          project_id: string
          user_id: string
        }
        Insert: {
          created_at?: string
          description?: string | null
          file_name: string
          file_path: string
          file_size: number
          file_type: string
          id?: string
          project_id: string
          user_id: string
        }
        Update: {
          created_at?: string
          description?: string | null
          file_name?: string
          file_path?: string
          file_size?: number
          file_type?: string
          id?: string
          project_id?: string
          user_id?: string
        }
        Relationships: [
          {
            foreignKeyName: "project_assets_project_id_fkey"
            columns: ["project_id"]
            isOneToOne: false
            referencedRelation: "projects"
            referencedColumns: ["id"]
          },
        ]
      }
      project_members: {
        Row: {
          id: string
          joined_at: string
          project_id: string
          role: Database["public"]["Enums"]["team_role"]
          user_id: string
        }
        Insert: {
          id?: string
          joined_at?: string
          project_id: string
          role?: Database["public"]["Enums"]["team_role"]
          user_id: string
        }
        Update: {
          id?: string
          joined_at?: string
          project_id?: string
          role?: Database["public"]["Enums"]["team_role"]
          user_id?: string
        }
        Relationships: [
          {
            foreignKeyName: "project_members_project_id_fkey"
            columns: ["project_id"]
            isOneToOne: false
            referencedRelation: "projects"
            referencedColumns: ["id"]
          },
        ]
      }
      project_messages: {
        Row: {
          content: string
          created_at: string
          id: string
          project_id: string
          updated_at: string
          user_id: string
        }
        Insert: {
          content: string
          created_at?: string
          id?: string
          project_id: string
          updated_at?: string
          user_id: string
        }
        Update: {
          content?: string
          created_at?: string
          id?: string
          project_id?: string
          updated_at?: string
          user_id?: string
        }
        Relationships: [
          {
            foreignKeyName: "project_messages_project_id_fkey"
            columns: ["project_id"]
            isOneToOne: false
            referencedRelation: "projects"
            referencedColumns: ["id"]
          },
        ]
      }
      project_notes: {
        Row: {
          content: string
          created_at: string
          id: string
          project_id: string
          title: string
          updated_at: string
          user_id: string
        }
        Insert: {
          content: string
          created_at?: string
          id?: string
          project_id: string
          title: string
          updated_at?: string
          user_id: string
        }
        Update: {
          content?: string
          created_at?: string
          id?: string
          project_id?: string
          title?: string
          updated_at?: string
          user_id?: string
        }
        Relationships: [
          {
            foreignKeyName: "project_notes_project_id_fkey"
            columns: ["project_id"]
            isOneToOne: false
            referencedRelation: "projects"
            referencedColumns: ["id"]
          },
        ]
      }
      projects: {
        Row: {
          client_name: string | null
          created_at: string
          created_by: string
          creator_id: string | null
          deadline: string | null
          description: string | null
          id: string
          name: string
          start_date: string | null
          status: string
          updated_at: string
        }
        Insert: {
          client_name?: string | null
          created_at?: string
          created_by: string
          creator_id?: string | null
          deadline?: string | null
          description?: string | null
          id?: string
          name: string
          start_date?: string | null
          status?: string
          updated_at?: string
        }
        Update: {
          client_name?: string | null
          created_at?: string
          created_by?: string
          creator_id?: string | null
          deadline?: string | null
          description?: string | null
          id?: string
          name?: string
          start_date?: string | null
          status?: string
          updated_at?: string
        }
        Relationships: []
      }
      role_definitions: {
        Row: {
          description: string | null
          role_name: string
        }
        Insert: {
          description?: string | null
          role_name: string
        }
        Update: {
          description?: string | null
          role_name?: string
        }
        Relationships: []
      }
      rsvp: {
        Row: {
          created_at: string | null
          id: number
          jumlah_tamu: number
          kehadiran: string
          nama: string
          pesan: string | null
        }
        Insert: {
          created_at?: string | null
          id?: number
          jumlah_tamu?: number
          kehadiran: string
          nama: string
          pesan?: string | null
        }
        Update: {
          created_at?: string | null
          id?: number
          jumlah_tamu?: number
          kehadiran?: string
          nama?: string
          pesan?: string | null
        }
        Relationships: []
      }
      showcase_projects: {
        Row: {
          ai_summary: string | null
          created_at: string
          description: string | null
          github_url: string | null
          id: string
          image: string | null
          image_upload_path: string | null
          key_features: string[] | null
          language_preference: string
          repo_stars: number | null
          screenshot_url: string | null
          tags: string[] | null
          title: string | null
          url: string
          user_id: string
          website_url: string | null
        }
        Insert: {
          ai_summary?: string | null
          created_at?: string
          description?: string | null
          github_url?: string | null
          id?: string
          image?: string | null
          image_upload_path?: string | null
          key_features?: string[] | null
          language_preference?: string
          repo_stars?: number | null
          screenshot_url?: string | null
          tags?: string[] | null
          title?: string | null
          url: string
          user_id: string
          website_url?: string | null
        }
        Update: {
          ai_summary?: string | null
          created_at?: string
          description?: string | null
          github_url?: string | null
          id?: string
          image?: string | null
          image_upload_path?: string | null
          key_features?: string[] | null
          language_preference?: string
          repo_stars?: number | null
          screenshot_url?: string | null
          tags?: string[] | null
          title?: string | null
          url?: string
          user_id?: string
          website_url?: string | null
        }
        Relationships: [
          {
            foreignKeyName: "showcase_projects_user_id_fkey"
            columns: ["user_id"]
            isOneToOne: false
            referencedRelation: "showcase_users"
            referencedColumns: ["id"]
          },
        ]
      }
      showcase_users: {
        Row: {
          created_at: string
          email: string
          id: string
          name: string
          username: string
        }
        Insert: {
          created_at?: string
          email: string
          id?: string
          name: string
          username: string
        }
        Update: {
          created_at?: string
          email?: string
          id?: string
          name?: string
          username?: string
        }
        Relationships: []
      }
      task_comments: {
        Row: {
          content: string
          created_at: string
          id: string
          task_id: string
          updated_at: string
          user_id: string
        }
        Insert: {
          content: string
          created_at?: string
          id?: string
          task_id: string
          updated_at?: string
          user_id: string
        }
        Update: {
          content?: string
          created_at?: string
          id?: string
          task_id?: string
          updated_at?: string
          user_id?: string
        }
        Relationships: [
          {
            foreignKeyName: "task_comments_task_id_fkey"
            columns: ["task_id"]
            isOneToOne: false
            referencedRelation: "tasks"
            referencedColumns: ["id"]
          },
        ]
      }
      tasks: {
        Row: {
          assigned_to: string | null
          created_at: string
          created_by: string
          deadline: string | null
          description: string | null
          id: string
          priority: string
          project_id: string
          status: string
          title: string
          updated_at: string
        }
        Insert: {
          assigned_to?: string | null
          created_at?: string
          created_by: string
          deadline?: string | null
          description?: string | null
          id?: string
          priority?: string
          project_id: string
          status?: string
          title: string
          updated_at?: string
        }
        Update: {
          assigned_to?: string | null
          created_at?: string
          created_by?: string
          deadline?: string | null
          description?: string | null
          id?: string
          priority?: string
          project_id?: string
          status?: string
          title?: string
          updated_at?: string
        }
        Relationships: [
          {
            foreignKeyName: "tasks_project_id_fkey"
            columns: ["project_id"]
            isOneToOne: false
            referencedRelation: "projects"
            referencedColumns: ["id"]
          },
        ]
      }
      user_roles: {
        Row: {
          created_at: string
          id: string
          plan: Database["public"]["Enums"]["user_plan"]
          updated_at: string
          user_id: string
        }
        Insert: {
          created_at?: string
          id?: string
          plan?: Database["public"]["Enums"]["user_plan"]
          updated_at?: string
          user_id: string
        }
        Update: {
          created_at?: string
          id?: string
          plan?: Database["public"]["Enums"]["user_plan"]
          updated_at?: string
          user_id?: string
        }
        Relationships: []
      }
    }
    Views: {
      [_ in never]: never
    }
    Functions: {
      calculate_kos_rating: {
        Args: { kos_listing_id: string }
        Returns: {
          avg_rating: number
          total_reviews: number
        }[]
      }
      get_user_by_email: {
        Args: { email_address: string }
        Returns: {
          email: string
          id: string
        }[]
      }
      get_user_id_by_email: {
        Args: { email_input: string }
        Returns: string
      }
      get_user_id_by_username: {
        Args: { username_input: string }
        Returns: string
      }
      is_project_admin: {
        Args: { _project_id: string; _user_id: string }
        Returns: boolean
      }
      is_project_member: {
        Args: { _project_id: string; _user_id: string }
        Returns: boolean
      }
    }
    Enums: {
      team_role: "developer" | "designer" | "project_manager" | "member"
      user_plan: "free" | "pro"
    }
    CompositeTypes: {
      [_ in never]: never
    }
  }
}

type DatabaseWithoutInternals = Omit<Database, "__InternalSupabase">

type DefaultSchema = DatabaseWithoutInternals[Extract<keyof Database, "public">]

export type Tables<
  DefaultSchemaTableNameOrOptions extends
    | keyof (DefaultSchema["Tables"] & DefaultSchema["Views"])
    | { schema: keyof DatabaseWithoutInternals },
  TableName extends DefaultSchemaTableNameOrOptions extends {
    schema: keyof DatabaseWithoutInternals
  }
    ? keyof (DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Tables"] &
        DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Views"])
    : never = never,
> = DefaultSchemaTableNameOrOptions extends {
  schema: keyof DatabaseWithoutInternals
}
  ? (DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Tables"] &
      DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Views"])[TableName] extends {
      Row: infer R
    }
    ? R
    : never
  : DefaultSchemaTableNameOrOptions extends keyof (DefaultSchema["Tables"] &
        DefaultSchema["Views"])
    ? (DefaultSchema["Tables"] &
        DefaultSchema["Views"])[DefaultSchemaTableNameOrOptions] extends {
        Row: infer R
      }
      ? R
      : never
    : never

export type TablesInsert<
  DefaultSchemaTableNameOrOptions extends
    | keyof DefaultSchema["Tables"]
    | { schema: keyof DatabaseWithoutInternals },
  TableName extends DefaultSchemaTableNameOrOptions extends {
    schema: keyof DatabaseWithoutInternals
  }
    ? keyof DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Tables"]
    : never = never,
> = DefaultSchemaTableNameOrOptions extends {
  schema: keyof DatabaseWithoutInternals
}
  ? DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Tables"][TableName] extends {
      Insert: infer I
    }
    ? I
    : never
  : DefaultSchemaTableNameOrOptions extends keyof DefaultSchema["Tables"]
    ? DefaultSchema["Tables"][DefaultSchemaTableNameOrOptions] extends {
        Insert: infer I
      }
      ? I
      : never
    : never

export type TablesUpdate<
  DefaultSchemaTableNameOrOptions extends
    | keyof DefaultSchema["Tables"]
    | { schema: keyof DatabaseWithoutInternals },
  TableName extends DefaultSchemaTableNameOrOptions extends {
    schema: keyof DatabaseWithoutInternals
  }
    ? keyof DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Tables"]
    : never = never,
> = DefaultSchemaTableNameOrOptions extends {
  schema: keyof DatabaseWithoutInternals
}
  ? DatabaseWithoutInternals[DefaultSchemaTableNameOrOptions["schema"]]["Tables"][TableName] extends {
      Update: infer U
    }
    ? U
    : never
  : DefaultSchemaTableNameOrOptions extends keyof DefaultSchema["Tables"]
    ? DefaultSchema["Tables"][DefaultSchemaTableNameOrOptions] extends {
        Update: infer U
      }
      ? U
      : never
    : never

export type Enums<
  DefaultSchemaEnumNameOrOptions extends
    | keyof DefaultSchema["Enums"]
    | { schema: keyof DatabaseWithoutInternals },
  EnumName extends DefaultSchemaEnumNameOrOptions extends {
    schema: keyof DatabaseWithoutInternals
  }
    ? keyof DatabaseWithoutInternals[DefaultSchemaEnumNameOrOptions["schema"]]["Enums"]
    : never = never,
> = DefaultSchemaEnumNameOrOptions extends {
  schema: keyof DatabaseWithoutInternals
}
  ? DatabaseWithoutInternals[DefaultSchemaEnumNameOrOptions["schema"]]["Enums"][EnumName]
  : DefaultSchemaEnumNameOrOptions extends keyof DefaultSchema["Enums"]
    ? DefaultSchema["Enums"][DefaultSchemaEnumNameOrOptions]
    : never

export type CompositeTypes<
  PublicCompositeTypeNameOrOptions extends
    | keyof DefaultSchema["CompositeTypes"]
    | { schema: keyof DatabaseWithoutInternals },
  CompositeTypeName extends PublicCompositeTypeNameOrOptions extends {
    schema: keyof DatabaseWithoutInternals
  }
    ? keyof DatabaseWithoutInternals[PublicCompositeTypeNameOrOptions["schema"]]["CompositeTypes"]
    : never = never,
> = PublicCompositeTypeNameOrOptions extends {
  schema: keyof DatabaseWithoutInternals
}
  ? DatabaseWithoutInternals[PublicCompositeTypeNameOrOptions["schema"]]["CompositeTypes"][CompositeTypeName]
  : PublicCompositeTypeNameOrOptions extends keyof DefaultSchema["CompositeTypes"]
    ? DefaultSchema["CompositeTypes"][PublicCompositeTypeNameOrOptions]
    : never

export const Constants = {
  public: {
    Enums: {
      team_role: ["developer", "designer", "project_manager", "member"],
      user_plan: ["free", "pro"],
    },
  },
} as const
